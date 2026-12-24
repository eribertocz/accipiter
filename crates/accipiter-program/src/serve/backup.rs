//! `accipiter backup verify` (ADM-10.9): the check of a copy of the durable and seals places,
//! made while Accipiter was stopped. It runs the verification of AUD-8.3a over every period of
//! the copy, without the seal copy and the time-stamp services, then checks the form of every
//! object of both directories that Accipiter writes.
//!
//! It trusts the public key of `audit.seal_signing_key`, the only thing it uses of the
//! configuration, and the keys of `--keys`; never the keys inside the copy. It opens no network
//! connection, takes no lock and writes nothing. It prints and exits as `accipiter audit verify`
//! does (AUD-8.4a); an object of another form is `ACC_AUD_UNAVAILABLE`. A broken audit log is
//! reported first.

use std::path::{Path, PathBuf};

use accipiter_audit::{SealKey, SealKeySet, durable_form, seals_form, verify_places};
use accipiter_cache::mark_form;
use accipiter_core::{AuditRange, Verification};
use accipiter_ports::{ObjectForm, ObjectKey, ObjectStore, UtcTimestamp};
use accipiter_receipt::receipt_key_form;
use accipiter_semantic::model_form;
use accipiter_session::session_form;
use accipiter_storage::places::{PlaceKind, open_place_copy};
use accipiter_storage::receipts::kept_receipt_form;
use accipiter_storage::requests::request_form;
use accipiter_storage::secrets::SecretReader;

use super::issuers::issuers_form;
use super::verify::{Verified, key_set, printed};
use crate::configuration::{Configuration, load_without_secrets, reference_schema};

/// Checks the copy in the directory `source` with the seal signing key of `config` and the
/// trusted keys of the file `keys`.
pub fn run(config: &Path, source: &Path, keys: Option<&Path>) -> Verified {
    let trusted = match keys {
        Some(keys) => match key_set(keys) {
            Some(trusted) => trusted,
            None => return Verified::KeysInvalid,
        },
        None => SealKeySet::default(),
    };
    let configuration =
        match load_without_secrets(&[PathBuf::from(config)], &reference_schema().schema) {
            Ok(configuration) => configuration,
            Err(report) => return Verified::Printed(report.text(), 1),
        };
    printed(async {
        let own = own_key(&configuration)?;
        verify(source, &trusted.with_key_of(&own)).await
    })
}

/// The seal signing key of `configuration`; `None` when it cannot be read.
fn own_key(configuration: &Configuration) -> Option<SealKey> {
    let secrets = SecretReader::declared(configuration.secrets_directory.as_deref()).ok()?;
    let name = &configuration.startup.seal_key;
    let key = secrets.signing_key(name).ok()?;
    SealKey::from_pkcs8(key.pkcs8()).ok()
}

/// The verification of the copy in `source`; `None` when a place cannot be read, or an intact log
/// lies beside an object of another form.
async fn verify(source: &Path, keys: &SealKeySet) -> Option<Verification> {
    let durable = open_place_copy(PlaceKind::Durable, &source.join("durable"))
        .await
        .ok()?;
    let seals = open_place_copy(PlaceKind::Seals, &source.join("seals"))
        .await
        .ok()?;
    let every_period = AuditRange::new(
        UtcTimestamp::from_unix_nanoseconds(i128::MIN),
        UtcTimestamp::from_unix_nanoseconds(i128::MAX),
    )?;
    let verification = verify_places(&durable, &seals, keys, &every_period)
        .await
        .ok()?;
    if verification.discrepancy.is_none() {
        check_forms(&durable, durable_object_form).await?;
        check_forms(&seals, seals_form).await?;
    }
    Some(verification)
}

/// Reads every object of `place`; `None` when one cannot be read or `form` finds it of another
/// form.
async fn check_forms(
    place: &impl ObjectStore,
    form: fn(&ObjectKey, &[u8]) -> ObjectForm,
) -> Option<()> {
    for entry in place.list(None).await.ok()? {
        let stored = place.read(&entry.key).await.ok()??;
        if form(&entry.key, &stored.bytes) == ObjectForm::Invalid {
            return None;
        }
    }
    Some(())
}

/// The form of an object of the durable place, as the component that writes its folder gives it.
fn durable_object_form(key: &ObjectKey, bytes: &[u8]) -> ObjectForm {
    durable_form(key, bytes)
        .or_else(|| kept_receipt_form(key, bytes))
        .or_else(|| request_form(key, bytes))
        .or_else(|| receipt_key_form(key, bytes))
        .or_else(|| session_form(key, bytes))
        .or_else(|| model_form(key, bytes))
        .or_else(|| issuers_form(key, bytes))
        .or_else(|| mark_form(key, bytes))
}
