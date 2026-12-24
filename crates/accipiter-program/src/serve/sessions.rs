//! The session component of `serve`, wired into the core (ENG-2.2): the ticket key read from
//! the secrets directory, the key history in the durable place and the list of closed sessions
//! in the work place (SES-2.9, SES-7.2), read again on a timer (OPS-3.3); the publication
//! offered and the list of adoptions (SES-4.1); the model registry; Menura's validation of a
//! model against a publication (SES-4.4); and the list of time zones, read from a worker
//! process (SES-3.3).

use std::sync::Arc;
use std::time::Duration;

use accipiter_core::interfaces::{ActiveModels, CatalogDocuments, Sessions};
use accipiter_core::{Clock, SystemRandomness};
use accipiter_ports::{
    ModelCompatibility, ModelVersions, ObjectKey, ReadOnlyStore, StoreError, TimeZoneNames,
};
use accipiter_semantic::{DurableModelRegistry, validate_model};
use accipiter_session::{
    AdoptionList, MergusEnvironment, Publications, SessionService, SessionServices,
    SessionSettings, SessionTickets, TicketKey, TicketSettings,
};
use accipiter_storage::places::{Place, Places, StorageCode, WorkPlace};
use accipiter_storage::secrets::SecretReader;

use super::ServeFailure;
use super::data::DataInputs;
use super::keys::{ReadKeys, SESSION_SIGNING_KEY};
use super::pool::time_zones;
use super::publication::Catalog;
use super::secrets::failure;
use crate::configuration::SessionConfiguration;

/// How often the background task asks whether a read of the list of closed sessions is due.
/// The interval of the reads themselves is measured with the injected clock (ENG-4.2).
const WAKE_INTERVAL: Duration = Duration::from_secs(1);

/// What the session component is built from.
pub struct SessionInputs {
    /// `[sessions]` and `deployment.closed_sessions_poll_seconds`.
    pub configuration: SessionConfiguration,
    /// `identity.resource`: the `iss` of every ticket.
    pub resource: String,
    /// `mergus.environment`: the `env` of every ticket, and the list of adoptions read.
    pub environment: MergusEnvironment,
    /// `business_time_zone` (SES-3.3).
    pub business_time_zone: String,
}

/// What the session component reads that the data request path builds.
pub struct SessionSources<'a> {
    /// The opened places.
    pub places: &'static Places,
    /// The secrets directory.
    pub secrets: &'a SecretReader,
    /// The signing keys read before the ticket-signing key, which it must differ from
    /// (OPS-4.3a).
    pub keys: ReadKeys,
    /// The publication offered.
    pub publications: Arc<Publications>,
    /// The Mergus catalog the adopted publications are read again from (SES-6.6).
    pub catalog: &'static Catalog,
    /// The active model.
    pub models: Arc<dyn ActiveModels>,
    /// Every registered model version.
    pub versions: Arc<dyn ModelVersions>,
    /// The list of time zones (SES-3.3).
    pub time_zones: Arc<dyn TimeZoneNames>,
    /// The clock.
    pub clock: Arc<dyn Clock>,
}

impl<'a> SessionSources<'a> {
    /// The sources of `inputs`, with the keys read before the ticket-signing one.
    pub async fn of(
        inputs: &DataInputs<'a>,
        keys: ReadKeys,
        catalog: &'static Catalog,
        registry: &Arc<DurableModelRegistry<&'static Place>>,
        clock: &Arc<dyn Clock>,
    ) -> Self {
        Self {
            places: inputs.places,
            secrets: inputs.secrets,
            keys,
            publications: Arc::clone(&inputs.publications),
            catalog,
            models: Arc::clone(registry) as Arc<dyn ActiveModels>,
            versions: Arc::clone(registry) as Arc<dyn ModelVersions>,
            time_zones: time_zones(inputs, clock).await,
            clock: Arc::clone(clock),
        }
    }
}

/// The session functions of `inputs` over `sources`; the list of closed sessions is then read
/// again in the background whenever a read is due (OPS-3.3).
///
/// # Errors
///
/// [`ServeFailure`] when the ticket key cannot be read, is a key read before (OPS-4.3a), or
/// the key history cannot be listed.
pub async fn session_service(
    inputs: SessionInputs,
    mut sources: SessionSources<'_>,
) -> Result<Arc<dyn Sessions>, ServeFailure> {
    let configuration = &inputs.configuration;
    let key = ticket_key(configuration, &mut sources)?;
    let settings = TicketSettings {
        resource: inputs.resource.clone(),
        environment: inputs.environment.as_str().to_owned(),
        max_duration_seconds: configuration.max_duration_seconds,
        closed_sessions_poll: configuration.closed_sessions_poll,
    };
    let tickets: Arc<SessionTickets<&'static Place, &'static WorkPlace>> = Arc::new(
        SessionTickets::start(
            key,
            settings,
            sources.places.durable(),
            sources.places.work(),
            Arc::clone(&sources.clock),
            Arc::new(SystemRandomness::new()),
        )
        .await
        .map_err(storage_failure)?,
    );
    poll(Arc::clone(&tickets));
    let services = SessionServices {
        publications: sources.publications,
        adoptions: Arc::new(AdoptionList::new(
            sources.places.durable(),
            sources.catalog,
            inputs.environment.clone(),
        )),
        models: sources.models,
        versions: sources.versions,
        compatibility: Arc::new(MenuraCompatibility),
        time_zones: sources.time_zones,
        clock: sources.clock,
    };
    let settings = SessionSettings {
        default_duration_seconds: configuration.default_duration_seconds,
        max_duration_seconds: configuration.max_duration_seconds,
        allow_client_time_zone: configuration.allow_client_time_zone,
        expiry_margin_seconds: configuration.expiry_margin_seconds,
        business_time_zone: inputs.business_time_zone,
    };
    Ok(Arc::new(SessionService::new(tickets, services, settings)))
}

/// The ticket-signing key of `configuration`, read from the secrets directory of `sources` and
/// compared with the signing keys read before it (SES-2.9, OPS-4.1a, OPS-4.3a).
///
/// # Errors
///
/// [`ServeFailure`] when the key cannot be read or is a key read before.
fn ticket_key(
    configuration: &SessionConfiguration,
    sources: &mut SessionSources<'_>,
) -> Result<TicketKey, ServeFailure> {
    let signing_key = sources
        .secrets
        .signing_key(&configuration.signing_key)
        .map_err(|error| failure(&error))?;
    sources
        .keys
        .signing(SESSION_SIGNING_KEY, signing_key.public_key())?;
    TicketKey::from_pkcs8(signing_key.pkcs8()).map_err(|_| ServeFailure::SecretInvalid)
}

/// The failure of a place that cannot be listed at start-up.
fn storage_failure(error: StoreError) -> ServeFailure {
    ServeFailure::Storage(StorageCode::Client(error.code()))
}

/// Reads the list of closed sessions and the key history whenever a read is due, until the
/// runtime stops (SES-7.2, SES-2.9, OPS-3.3).
fn poll(tickets: Arc<SessionTickets<&'static Place, &'static WorkPlace>>) {
    drop(tokio::spawn(async move {
        loop {
            tokio::time::sleep(WAKE_INTERVAL).await;
            tickets.poll_if_due().await;
        }
    }));
}

/// The Mergus catalog, shared by the adoption and the sessions.
impl ReadOnlyStore for &Catalog {
    async fn read(&self, key: &ObjectKey) -> Result<Option<Vec<u8>>, StoreError> {
        (**self).read(key).await
    }

    async fn list(&self, prefix: &ObjectKey) -> Result<Vec<ObjectKey>, StoreError> {
        (**self).list(prefix).await
    }
}

/// Menura's validation of a model against the catalog state of a publication, in strict mode
/// (SES-4.4, SES-6.3).
struct MenuraCompatibility;

impl ModelCompatibility for MenuraCompatibility {
    fn is_compatible(&self, model: &[u8], catalog: &CatalogDocuments) -> bool {
        validate_model(model, catalog).is_ok()
    }
}
