//! What the tests of the session functions share: stores in
//! memory and test implementations of the active model, the model versions, the compatibility of
//! a model and the list of time zones. The publications are the example manifests Mergus
//! publishes at the commit Accipiter pins (TST-3.5), fetched by `just upstream`; without them
//! the tests skip with one line, or fail when `CI` is set.

use std::collections::{BTreeMap, BTreeSet};
use std::future::Future;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use super::{Shared, key, settings};
use accipiter_contracts::codes::ErrorCode;
use accipiter_contracts::documents::session::{OpenSessionBody, Session};
use accipiter_contracts::{NonEmptyText, SessionTicket, Timestamp};
use accipiter_ports::{
    ActiveModel, ActiveModelState, ActiveModels, CatalogDocuments, Identity, IssuerId, Lane,
    ManifestId, ModelCompatibility, ModelRegistryError, ModelVersion, ModelVersions, ObjectKey,
    PortFuture, ReadOnlyStore, SeededRandomness, SessionAnswer, SessionOperation, SessionRefusal,
    SessionReply, Sessions, StoreError, Subject, TestClock, TimeZoneNames, TimeZonesUnavailable,
    UserType, UtcTimestamp,
};
use accipiter_session::{
    AdoptionList, MergusEnvironment, Publication, Publications, SessionService, SessionServices,
    SessionSettings, SessionTickets, read_manifest,
};
use serde_json::Value;

/// The Mergus commit of TST-3.5.
pub const MERGUS_COMMIT: &str = "9989f3944adb52786f3e6400269cd0a18324c770";

/// The keys of the catalog documents both example manifests name.
pub const SCHEMA_KEY: &str = "ducklake%3Aprod/schema/42.json";
pub const STATE_KEY: &str = "ducklake%3Aprod/state/42.json";

/// 2026-11-29T12:00:00Z: when the first example was adopted.
pub const FIRST_ADOPTED: i64 = 1_795_953_600;

/// 2026-11-30T12:00:00Z: when the second example was adopted, and when the tests start.
pub const SECOND_ADOPTED: i64 = 1_796_040_000;

/// 2026-12-06T12:00:00Z: the `readable_until` of both examples.
pub const READABLE_UNTIL: i64 = 1_796_558_400;

pub const HOUR: i64 = 3_600;

/// The model the tests activate first, and the one they activate later.
pub const MODEL: &str = "4f2a4f2a4f2a4f2a4f2a4f2a4f2a4f2a4f2a4f2a4f2a4f2a4f2a4f2a4f2a4f2a";
pub const NEXT_MODEL: &str = "5b3c5b3c5b3c5b3c5b3c5b3c5b3c5b3c5b3c5b3c5b3c5b3c5b3c5b3c5b3c5b3c";

pub fn seconds(seconds: i64) -> UtcTimestamp {
    UtcTimestamp::from_unix_nanoseconds(i128::from(seconds) * 1_000_000_000)
}

/// The example manifests of `valid`, by file name, or `None` when the upstream data is absent
/// outside CI.
pub fn examples() -> Option<BTreeMap<String, Vec<u8>>> {
    let directory = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../target/upstream/mergus")
        .join(MERGUS_COMMIT)
        .join("schemas/mergus_manifest/v1/valid");
    let Ok(entries) = std::fs::read_dir(&directory) else {
        assert!(
            std::env::var_os("CI").is_none(),
            "the Mergus examples are absent: run `just upstream`"
        );
        println!("skip: the Mergus examples are absent; run `just upstream`");
        return None;
    };
    let mut files = BTreeMap::new();
    for entry in entries {
        let path = entry.unwrap().path();
        let name = path.file_name().unwrap().to_string_lossy().into_owned();
        files.insert(name, std::fs::read(&path).unwrap());
    }
    Some(files)
}

/// A catalog in memory, which a test can make unreachable.
#[derive(Default)]
pub struct MemoryCatalog {
    pub objects: Mutex<BTreeMap<String, Vec<u8>>>,
    pub unreachable: AtomicBool,
}

impl ReadOnlyStore for MemoryCatalog {
    fn read(
        &self,
        key: &ObjectKey,
    ) -> impl Future<Output = Result<Option<Vec<u8>>, StoreError>> + Send {
        let read = if self.unreachable.load(Ordering::SeqCst) {
            Err(StoreError::Unavailable)
        } else {
            Ok(self.objects.lock().unwrap().get(key.as_str()).cloned())
        };
        std::future::ready(read)
    }

    fn list(
        &self,
        prefix: &ObjectKey,
    ) -> impl std::future::Future<Output = Result<Vec<ObjectKey>, StoreError>> + Send {
        let folder = format!("{}/", prefix.as_str());
        if self.unreachable.load(Ordering::SeqCst) {
            return std::future::ready(Err(StoreError::Unavailable));
        }
        let objects = self.objects.lock().unwrap();
        let keys = objects.keys().filter(|key| key.starts_with(&folder));
        std::future::ready(Ok(keys.filter_map(|key| ObjectKey::new(key)).collect()))
    }
}

/// The catalog a test shares with the list of adoptions.
#[derive(Clone, Default)]
pub struct SharedCatalog(pub Arc<MemoryCatalog>);

impl ReadOnlyStore for SharedCatalog {
    fn read(
        &self,
        key: &ObjectKey,
    ) -> impl Future<Output = Result<Option<Vec<u8>>, StoreError>> + Send {
        self.0.read(key)
    }

    fn list(
        &self,
        prefix: &ObjectKey,
    ) -> impl Future<Output = Result<Vec<ObjectKey>, StoreError>> + Send {
        self.0.list(prefix)
    }
}

/// The active model, which a test may change or remove.
pub struct TestModels(pub Mutex<Option<String>>);

impl ActiveModels for TestModels {
    fn active_model(&self) -> PortFuture<'_, Result<ActiveModelState, ModelRegistryError>> {
        let active = self.0.lock().unwrap().clone();
        Box::pin(async move {
            Ok(active.map_or(ActiveModelState::None, |version| {
                ActiveModelState::Active(ActiveModel::new(
                    ModelVersion::new(&version).unwrap(),
                    seconds(FIRST_ADOPTED),
                    format!("model {version}").into_bytes(),
                ))
            }))
        })
    }
}

/// Every registered version: both models of the tests.
pub struct TestVersions;

impl ModelVersions for TestVersions {
    fn model_content<'a>(
        &'a self,
        version: &'a ModelVersion,
    ) -> PortFuture<'a, Result<Vec<u8>, ModelRegistryError>> {
        let known = [MODEL, NEXT_MODEL].contains(&version.as_str());
        Box::pin(async move {
            if known {
                Ok(Vec::new())
            } else {
                Err(ModelRegistryError::NotFound)
            }
        })
    }
}

/// A model is compatible with every publication unless a test says otherwise.
#[derive(Default)]
pub struct TestCompatibility(pub AtomicBool);

impl ModelCompatibility for TestCompatibility {
    fn is_compatible(&self, _model: &[u8], _catalog: &CatalogDocuments) -> bool {
        !self.0.load(Ordering::SeqCst)
    }
}

/// The list of time zones, unreadable until a test sets it.
pub struct TestTimeZones(pub Mutex<Option<BTreeSet<String>>>);

impl TimeZoneNames for TestTimeZones {
    fn names(&self) -> PortFuture<'_, Result<BTreeSet<String>, TimeZonesUnavailable>> {
        let names = self.0.lock().unwrap().clone();
        Box::pin(async move { names.ok_or(TimeZonesUnavailable) })
    }
}

/// What a test drives: the stores, the clock, the doubles and the session functions.
pub struct World {
    pub clock: Arc<TestClock>,
    pub durable: Shared,
    pub catalog: SharedCatalog,
    pub catalog_publications: (Publication, Publication),
    pub publications: Arc<Publications>,
    pub models: Arc<TestModels>,
    pub compatibility: Arc<TestCompatibility>,
    pub time_zones: Arc<TestTimeZones>,
    pub tickets: Arc<SessionTickets<Shared, Shared>>,
    pub service: SessionService<Shared, Shared>,
}

/// The configuration of the tests: 8 hours by default, 24 at most, a margin of 1 hour.
pub fn session_settings(allow_client_time_zone: bool) -> SessionSettings {
    SessionSettings {
        default_duration_seconds: 28_800,
        max_duration_seconds: 86_400,
        allow_client_time_zone,
        expiry_margin_seconds: 3_600,
        business_time_zone: "America/La_Paz".to_owned(),
    }
}

/// A catalog where both examples are published, and their publications: the first, then the
/// one with a predecessor.
pub fn published() -> Option<(MemoryCatalog, Publication, Publication)> {
    let valid = examples()?;
    let catalog = MemoryCatalog::default();
    for manifest in valid.values() {
        let value: Value = serde_json::from_slice(manifest).unwrap();
        let id = value["manifest_id"].as_str().unwrap();
        let mut objects = catalog.objects.lock().unwrap();
        objects.insert(format!("manifests/{id}.json"), manifest.clone());
        objects.insert(SCHEMA_KEY.to_owned(), b"catalog schema".to_vec());
        objects.insert(STATE_KEY.to_owned(), b"catalog state".to_vec());
    }
    let read = |name: &str| {
        let value: Value = serde_json::from_slice(&valid[name]).unwrap();
        let id = ManifestId::new(value["manifest_id"].as_str().unwrap()).unwrap();
        futures_ready(read_manifest(&catalog, &id)).unwrap()
    };
    let first = read("first_manifest.json");
    let second = read("with_predecessor.json");
    Some((catalog, first, second))
}

/// The tickets of a replica that signs with the key of `seed`, its key history in `durable`.
pub async fn tickets(
    durable: &Shared,
    clock: &Arc<TestClock>,
    seed: u8,
) -> Arc<SessionTickets<Shared, Shared>> {
    let tickets = SessionTickets::start(
        key(seed),
        settings("prod"),
        durable.clone(),
        Shared::default(),
        clock.clone(),
        Arc::new(SeededRandomness::new(u64::from(seed))),
    )
    .await
    .unwrap();
    Arc::new(tickets)
}

/// Both examples adopted, the first at [`FIRST_ADOPTED`] and the second, offered now, at
/// [`SECOND_ADOPTED`]; the clock at `now`.
pub async fn world_at(now: i64, allow_client_time_zone: bool) -> Option<World> {
    let (catalog, first, second) = published()?;
    let catalog = SharedCatalog(Arc::new(catalog));
    let durable = Shared::default();
    let list = AdoptionList::new(
        durable.clone(),
        catalog.clone(),
        MergusEnvironment::new("prod").unwrap(),
    );
    list.record(&first, seconds(FIRST_ADOPTED)).await.unwrap();
    list.record(&second, seconds(SECOND_ADOPTED)).await.unwrap();
    let publications = Arc::new(Publications::new());
    publications.adopt(second.clone(), seconds(SECOND_ADOPTED));
    let clock = Arc::new(TestClock::new(seconds(now)));
    let tickets = tickets(&durable, &clock, 7).await;
    let models = Arc::new(TestModels(Mutex::new(Some(MODEL.to_owned()))));
    let compatibility = Arc::new(TestCompatibility::default());
    let names = ["America/La_Paz", "Europe/Madrid", "UTC"].map(str::to_owned);
    let time_zones = Arc::new(TestTimeZones(Mutex::new(Some(BTreeSet::from(names)))));
    let services = SessionServices {
        publications: publications.clone(),
        adoptions: Arc::new(list),
        models: models.clone(),
        versions: Arc::new(TestVersions),
        compatibility: compatibility.clone(),
        time_zones: time_zones.clone(),
        clock: clock.clone(),
    };
    let settings = session_settings(allow_client_time_zone);
    let service = SessionService::new(tickets.clone(), services, settings);
    Some(World {
        clock,
        durable,
        catalog,
        catalog_publications: (first, second),
        publications,
        models,
        compatibility,
        time_zones,
        tickets,
        service,
    })
}

pub async fn world() -> Option<World> {
    world_at(SECOND_ADOPTED, false).await
}

/// The output of `future`, which the memory catalog completes at its first poll.
pub fn futures_ready<F: Future>(future: F) -> F::Output {
    let mut future = std::pin::pin!(future);
    let mut context = std::task::Context::from_waker(std::task::Waker::noop());
    match future.as_mut().poll(&mut context) {
        std::task::Poll::Ready(output) => output,
        std::task::Poll::Pending => panic!("the memory catalog answers at once"),
    }
}

pub fn owner_of(issuer: &str, subject: &str) -> Identity {
    Identity {
        issuer_id: IssuerId::new(issuer.to_owned()).unwrap(),
        subject: Subject::new(subject.to_owned()).unwrap(),
        user_type: UserType::Internal,
        lane: Lane::new("screen".to_owned()),
        scopes: BTreeSet::new(),
        roles: BTreeSet::new(),
        attributes: BTreeMap::new(),
        actor: None,
        token_id: None,
        expires_at: seconds(READABLE_UNTIL),
    }
}

pub fn owner() -> Identity {
    owner_of("corporate", "u-1842")
}

pub fn text(value: &str) -> NonEmptyText {
    NonEmptyText::try_from(value.to_owned()).unwrap()
}

pub fn instant(value: &str) -> Timestamp {
    Timestamp::try_from(value.to_owned()).unwrap()
}

impl World {
    pub async fn call(
        &self,
        operation: SessionOperation,
        ticket: Option<&SessionTicket>,
    ) -> Result<SessionAnswer, SessionRefusal> {
        self.service.answer(&owner(), &operation, ticket).await
    }

    pub async fn open(&self, body: OpenSessionBody) -> Result<Session, SessionRefusal> {
        self.call(SessionOperation::Open(body), None)
            .await
            .map(|answer| session(answer.reply))
    }

    /// Moves the clock by `seconds`, then reads the list of closed sessions, as the poll does.
    pub async fn advance(&self, seconds: i64) {
        self.clock
            .advance(Duration::from_secs(u64::try_from(seconds).unwrap()));
        self.tickets.poll().await;
    }
}

pub fn session(reply: SessionReply) -> Session {
    match reply {
        SessionReply::Session(session) => *session,
        other => panic!("expected a session, got {other:?}"),
    }
}

pub fn ticket(session: &Session) -> SessionTicket {
    session.ticket.clone().unwrap()
}

pub fn refused(code: ErrorCode) -> SessionRefusal {
    SessionRefusal::of(code)
}

pub fn invalid(cause: &'static str) -> SessionRefusal {
    SessionRefusal {
        code: ErrorCode::SesTicketInvalid,
        exact: cause,
    }
}

/// A world whose publication offered is `publications`.
pub async fn world_without_publication(publications: Arc<Publications>) -> Option<World> {
    let mut world = world().await?;
    let clock = world.clock.clone();
    let tickets = SessionTickets::start(
        key(8),
        settings("prod"),
        Shared::default(),
        Shared::default(),
        clock.clone(),
        Arc::new(SeededRandomness::new(8)),
    )
    .await
    .unwrap();
    let services = SessionServices {
        publications: publications.clone(),
        adoptions: Arc::new(AdoptionList::new(
            Shared::default(),
            SharedCatalog::default(),
            MergusEnvironment::new("prod").unwrap(),
        )),
        models: world.models.clone(),
        versions: Arc::new(TestVersions),
        compatibility: world.compatibility.clone(),
        time_zones: world.time_zones.clone(),
        clock,
    };
    let tickets = Arc::new(tickets);
    world.service = SessionService::new(tickets.clone(), services, session_settings(false));
    world.tickets = tickets;
    world.publications = publications;
    Some(world)
}
