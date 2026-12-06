//! Adopting the publication of Mergus once, at start-up (SES-6.2, SES-6.3).
//!
//! The pointer of `mergus.environment` is read from the Mergus catalog, then the manifest it
//! names, checked against its contract, and the catalog documents; when a model is active, it is
//! validated against the catalog state in Menura's strict mode. If any step fails, Accipiter
//! still starts: the alarm `publication_rejected` is recorded with its reason (SES-6.4,
//! OPS-5.7) and no publication is offered, so data requests receive
//! `ACC_REC_NO_DATA_PUBLICATION` (REC-5.3).

use std::path::Path;
use std::sync::Arc;

use accipiter_ports::{Clock, ReadOnlyStore};
use accipiter_semantic::validate_model;
use accipiter_session::{
    AdoptionFailure, MergusEnvironment, Publication, Publications, read_publication,
};
use accipiter_storage::mergus::MergusCatalog;
use accipiter_storage::secrets::SecretsDirectory;

use super::ServeFailure;
use super::secrets::failure;
use crate::configuration::MergusSettings;

/// The alarm of a publication that is not adopted (ADM-6, SES-6.4).
const PUBLICATION_REJECTED: &str = "publication_rejected";

/// Opens the Mergus catalog of `mergus`, with its credentials read from `secrets_directory`,
/// and adopts its publication; there is no active model before the model registry (ADM-3).
///
/// # Errors
///
/// [`ServeFailure::SecretsPermissions`] or [`ServeFailure::SecretInvalid`] when the credentials
/// cannot be read from the secrets directory, as for every secret (OPS-4.1, OPS-4.1a).
pub async fn adopt_configured(
    mergus: Option<&MergusSettings>,
    secrets_directory: Option<&Path>,
    clock: Arc<dyn Clock>,
) -> Result<Publications, ServeFailure> {
    let Some(mergus) = mergus else {
        return Ok(adopt::<MergusCatalog>(None, None, clock.as_ref()).await);
    };
    let directory = secrets_directory.ok_or(ServeFailure::SecretInvalid)?;
    let secrets = SecretsDirectory::open(directory).map_err(|error| failure(&error))?;
    let credentials = secrets
        .s3_credentials(&mergus.credentials)
        .map_err(|error| failure(&error))?;
    let catalog = MergusCatalog::new(
        mergus.location.clone(),
        &mergus.endpoint,
        credentials,
        Arc::clone(&clock),
    );
    let publications = match &catalog {
        Ok(catalog) => adopt(Some((catalog, &mergus.environment)), None, clock.as_ref()).await,
        Err(_) => rejected(AdoptionFailure::CatalogUnavailable),
    };
    Ok(publications)
}

/// Adopts the publication the pointer of the environment names in `catalog`, validating
/// `active_model` against it when a model is active, at the time of `clock` (SES-6.2). A
/// failure records the alarm and leaves no publication adopted.
pub async fn adopt<R: ReadOnlyStore>(
    catalog: Option<(&R, &MergusEnvironment)>,
    active_model: Option<&[u8]>,
    clock: &dyn Clock,
) -> Publications {
    match adoptable(catalog, active_model).await {
        Ok(publication) => {
            let mut publications = Publications::new();
            publications.adopt(publication, clock.now_utc());
            publications
        }
        Err(failure) => rejected(failure),
    }
}

/// The publication, read whole and checked, with the active model valid against it.
async fn adoptable<R: ReadOnlyStore>(
    catalog: Option<(&R, &MergusEnvironment)>,
    active_model: Option<&[u8]>,
) -> Result<Publication, AdoptionFailure> {
    let (catalog, environment) = catalog.ok_or(AdoptionFailure::NotConfigured)?;
    let publication = read_publication(catalog, environment).await?;
    if let Some(model) = active_model {
        validate_model(model, &publication.catalog).map_err(|_| AdoptionFailure::ModelInvalid)?;
    }
    Ok(publication)
}

/// No publication adopted, after recording the alarm with the reason of `failure`.
fn rejected(failure: AdoptionFailure) -> Publications {
    record_alarm(failure);
    Publications::new()
}

/// Records the alarm `publication_rejected`: the metric `accipiter_alarms_total` with the label
/// `type`, and a technical event with the fixed reason (OPS-5.7, SES-6.4).
fn record_alarm(failure: AdoptionFailure) {
    tracing::info!(
        target: "accipiter::metric",
        metric = "accipiter_alarms_total",
        "type" = PUBLICATION_REJECTED,
        value = 1_u64
    );
    tracing::warn!(alarm = PUBLICATION_REJECTED, reason = failure.reason());
}

#[cfg(test)]
mod tests;
