//! The keys the real components of the request path take at start-up: the storage places, the
//! receipt signing key, the business time zone, the retention of the audit log, the data sources
//! of the `DuckDB` executor, the second approver of models and the worker processes of the one
//! lane (OPS-2.1, RCP-4.2, REC-2.6, RCP-2.8, EXD-4.1, ADM-3.4, LIM-1.1).
//!
//! In 0.3.0 every key of `[storage.durable]`, `[storage.seals]`, `[storage.work]` and
//! `[storage.local_temp]`, `receipts.signing_key` and `business_time_zone` are required
//! (ADM-2.9). From 0.4.0 `audit.retention_days` is required too, an integer of at least 1: the
//! receipt states the end of the retention (RCP-2.8, decision 0101). From 0.5.0
//! `audit.group_commit_ms`, `audit.group_max_records` and `audit.confirm_timeout_ms` are optional
//! integers within their ranges (AUD-6.3, AUD-6.6), `audit.seal_interval_seconds` and
//! `audit.seal_max_delay_seconds` are optional integers of at least 1 (AUD-7.1, AUD-7.4),
//! `audit.seal_signing_key`, the secret of the key that signs the seals, is required (AUD-7.2),
//! as every signing key is, and `audit.sealed_key` is required: the master key of the sealed
//! part of the audit log (AUD-5.2a). `[storage.durable_expiry]` is optional: its `credentials`
//! name the secret of the only credential that deletes in the durable bucket, for the expiry of
//! the audit log (OPS-2.2, AUD-9.9). `[executors.duckdb.sources]` is optional: without a source,
//! data requests answer `ACC_REC_NO_EXECUTOR`. `models.require_second_approver` is off by default.
//!
//! From 0.5.0 the durable, seals and work places may each be a local directory,
//! `url = "file:///<absolute path>"` with no `credentials` (OPS-2.8): a relative path, or
//! `credentials` on a local place, is `value not allowed`. `deployment.expected_replicas` is read
//! for OPS-2.9: a local place starts only when it is 1. From 0.6.0 `storage.owner_digest_key`,
//! the secret of the owner digest key, is required (OPS-2.14a).

mod audit;

use std::collections::BTreeSet;
use std::num::{NonZeroU32, NonZeroUsize};
use std::path::PathBuf;

use accipiter_audit::{GroupCommit, SealSettings};
use accipiter_receipt::Revocation;
use accipiter_storage::places::{
    BucketName, ExpectedReplicas, LocalDeclaration, MaxBytes, PlaceDeclaration, PlaceLocation,
    S3Endpoint, StorageDeclaration, local_path_from_url,
};
use accipiter_storage::secrets::SecretName;
use toml::{Table, Value};

use super::audit_forward::{AuditForwardSettings, audit_forward};
use super::form::table_at;
use super::limits::byte_size;
use super::merged::Found;
use super::problem::Problem;
use super::schema::SECRET_PREFIX;
use super::seal_services::{self, TimestampServiceSettings};
use audit::{audit_findings, audit_secret, group_commit, retention_days, seal_settings};

/// The dotted key of the owner digest key, required from 0.6.0 (OPS-2.14a).
const OWNER_DIGEST_KEY: &str = "storage.owner_digest_key";

/// The places that are `s3://` buckets or local directories (OPS-2.1, OPS-2.8, ADM-2.9).
const PLACES: [&str; 3] = ["durable", "seals", "work"];

/// The keys every such place requires.
const PLACE_KEYS: [&str; 2] = ["url", "max_bytes"];

/// The keys of `[storage.local_temp]`.
const LOCAL_KEYS: [&str; 2] = ["path", "max_bytes"];

/// What the start-up of the request path reads of the configuration.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StartupSettings {
    /// The storage places (OPS-2.1).
    pub storage: StorageDeclaration,
    /// `storage.owner_digest_key`: the secret of the owner digest key (OPS-2.14a, OPS-4.1a).
    pub owner_digest_key: SecretName,
    /// `deployment.expected_replicas`, as OPS-2.9 reads it.
    pub expected_replicas: ExpectedReplicas,
    /// `receipts.signing_key`: the secret of the receipt signing key (RCP-4.2, OPS-4.1a).
    pub receipt_key: SecretName,
    /// `[[receipts.revoked]]`: the receipt keys revoked in the configuration (RCP-4.6a).
    pub revocations: Vec<Revocation>,
    /// `business_time_zone` (REC-2.6).
    pub business_time_zone: String,
    /// `audit.retention_days`: the days the audit log is kept (RCP-2.8).
    pub audit_retention_days: NonZeroU32,
    /// `audit.sealed_key`: the secret of the master key of the sealed part (AUD-5.2a,
    /// OPS-4.1a).
    pub audit_sealed_key: SecretName,
    /// `audit.group_commit_ms`, `audit.group_max_records` and `audit.confirm_timeout_ms`, each
    /// with its default when absent (AUD-6.3, AUD-6.6).
    pub audit_group_commit: GroupCommit,
    /// `[audit.forward]`: where the audit log is forwarded, if anywhere (AUD-8.6, AUD-8.7).
    pub audit_forward: Option<AuditForwardSettings>,
    /// `audit.seal_interval_seconds` and `audit.seal_max_delay_seconds`, each with its default
    /// when absent (AUD-7.1, AUD-7.4).
    pub audit_seals: SealSettings,
    /// `audit.seal_signing_key`: the secret of the key that signs the seals (AUD-7.2).
    pub seal_key: SecretName,
    /// `[[audit.timestamps]]`: the time-stamp services of the seals (AUD-7.5).
    pub audit_timestamps: Vec<TimestampServiceSettings>,
    /// The names of `[executors.duckdb.sources.<name>]`: the data sources the executor serves
    /// (EXD-4.1).
    pub sources: BTreeSet<String>,
    /// `models.require_second_approver` (ADM-3.4).
    pub require_second_approver: bool,
    /// `limits.defaults.workers`: the worker processes of the one lane (LIM-1.1).
    pub workers: NonZeroUsize,
    /// `limits.defaults.worker_threads`.
    pub worker_threads: NonZeroU32,
}

/// Every missing key that 0.3.0 requires for start-up, and every value outside its form.
pub fn form_findings(table: &Table, found: &mut Vec<Found>) {
    let storage = table_at(table, "storage");
    for place in PLACES {
        let section = storage.and_then(|storage| table_at(storage, place));
        place_findings(place, section, found);
    }
    if storage
        .and_then(|storage| storage.get("owner_digest_key"))
        .is_none()
    {
        found.push((OWNER_DIGEST_KEY.to_owned(), Problem::Required));
    }
    let local = storage.and_then(|storage| table_at(storage, "local_temp"));
    for key in LOCAL_KEYS {
        let path = format!("storage.local_temp.{key}");
        match local.and_then(|section| section.get(key)) {
            None => found.push((path, Problem::Required)),
            Some(value) if !place_value_valid(key, value) => {
                found.push((path, Problem::ValueNotAllowed));
            }
            Some(_) => {}
        }
    }
    let receipts = table_at(table, "receipts");
    if receipts
        .and_then(|receipts| receipts.get("signing_key"))
        .is_none()
    {
        found.push(("receipts.signing_key".to_owned(), Problem::Required));
    }
    match table.get("business_time_zone").and_then(Value::as_str) {
        None => found.push(("business_time_zone".to_owned(), Problem::Required)),
        Some("") => found.push(("business_time_zone".to_owned(), Problem::ValueNotAllowed)),
        Some(_) => {}
    }
    audit_findings(table, found);
    seal_services::findings(table, found);
}

/// Every missing key of the place `place`, from its `section`, and every value outside its
/// form: an `s3://` place requires `credentials`, a local place refuses them (OPS-2.8).
pub(super) fn place_findings(place: &str, section: Option<&Table>, found: &mut Vec<Found>) {
    let path = |key: &str| format!("storage.{place}.{key}");
    for key in PLACE_KEYS {
        match section.and_then(|section| section.get(key)) {
            None => found.push((path(key), Problem::Required)),
            Some(value) if !place_value_valid(key, value) => {
                found.push((path(key), Problem::ValueNotAllowed));
            }
            Some(_) => {}
        }
    }
    let url = section
        .and_then(|section| section.get("url"))
        .and_then(Value::as_str);
    let local = url.is_some_and(|url| url.starts_with("file:"));
    match section.and_then(|section| section.get("credentials")) {
        None if !local => found.push((path("credentials"), Problem::Required)),
        Some(_) if local => found.push((path("credentials"), Problem::ValueNotAllowed)),
        Some(value) if !place_value_valid("credentials", value) => {
            found.push((path("credentials"), Problem::ValueNotAllowed));
        }
        _ => {}
    }
}

/// Whether `value` has the form of the key `key` of a place.
fn place_value_valid(key: &str, value: &Value) -> bool {
    let text = value.as_str();
    match key {
        "url" => text.is_some_and(|url| {
            BucketName::from_url(url).is_some() || local_path_from_url(url).is_some()
        }),
        "credentials" => text.and_then(secret).is_some(),
        "max_bytes" => text.and_then(max_bytes).is_some(),
        "path" => text.is_some_and(|path| !path.is_empty()),
        _ => false,
    }
}

/// The secret a reference `secret:<name>` names.
fn secret(reference: &str) -> Option<SecretName> {
    reference
        .strip_prefix(SECRET_PREFIX)
        .and_then(SecretName::new)
}

/// A size cap: a byte size of at least one byte.
fn max_bytes(text: &str) -> Option<MaxBytes> {
    byte_size(text).and_then(MaxBytes::new)
}

/// The names of `[executors.duckdb.sources.<name>]` (EXD-4.1).
fn sources(table: &Table) -> BTreeSet<String> {
    table_at(table, "executors")
        .and_then(|executors| table_at(executors, "duckdb"))
        .and_then(|engine| table_at(engine, "sources"))
        .map_or_else(BTreeSet::new, |sources| sources.keys().cloned().collect())
}

/// The secret of `[storage.durable_expiry].credentials`, if declared (OPS-2.2, AUD-9.9).
fn expiry_credentials(storage: &Table) -> Option<SecretName> {
    let section = table_at(storage, "durable_expiry")?;
    secret(section.get("credentials")?.as_str()?)
}

/// The start-up settings of a configuration whose form is valid, with the endpoint `s3` of
/// `[storage.s3]`.
pub fn startup(table: &Table, s3: Option<&S3Endpoint>) -> Option<StartupSettings> {
    let storage = table_at(table, "storage")?;
    let text =
        |section: &Table, key: &str| section.get(key).and_then(Value::as_str).map(str::to_owned);
    let place = |name: &str| place_declaration(table_at(storage, name)?);
    let local = table_at(storage, "local_temp")?;
    let defaults = table_at(table, "limits").and_then(|limits| table_at(limits, "defaults"))?;
    let count = |key: &str| defaults.get(key).and_then(Value::as_integer);
    Some(StartupSettings {
        storage: StorageDeclaration {
            s3: s3.cloned(),
            durable: place("durable")?,
            durable_expiry: expiry_credentials(storage),
            seals: place("seals")?,
            work: place("work")?,
            local_temporary: LocalDeclaration {
                path: PathBuf::from(text(local, "path")?),
                max_bytes: max_bytes(&text(local, "max_bytes")?)?,
            },
            seals_copy: seal_services::seals_copy(storage),
        },
        owner_digest_key: secret(&text(storage, "owner_digest_key")?)?,
        expected_replicas: expected_replicas(table),
        receipt_key: secret(&text(table_at(table, "receipts")?, "signing_key")?)?,
        revocations: super::revocations::revocations(table),
        business_time_zone: table.get("business_time_zone")?.as_str()?.to_owned(),
        audit_retention_days: retention_days(table_at(table, "audit")?.get("retention_days")?)?,
        audit_sealed_key: audit_secret(table, "sealed_key")?,
        audit_group_commit: group_commit(table)?,
        audit_forward: audit_forward(table),
        audit_seals: seal_settings(table)?,
        seal_key: audit_secret(table, "seal_signing_key")?,
        audit_timestamps: seal_services::timestamp_services(table)?,
        sources: sources(table),
        require_second_approver: table_at(table, "models")
            .and_then(|models| models.get("require_second_approver"))
            .and_then(Value::as_bool)
            .unwrap_or(false),
        workers: NonZeroUsize::new(usize::try_from(count("workers")?).ok()?)?,
        worker_threads: NonZeroU32::new(u32::try_from(count("worker_threads")?).ok()?)?,
    })
}

/// The place of `section`: a local directory for `file:///<absolute path>` (OPS-2.8), else an
/// `s3://` bucket with its credentials (OPS-2.1).
pub(super) fn place_declaration(section: &Table) -> Option<PlaceDeclaration> {
    let text = |key: &str| section.get(key).and_then(Value::as_str);
    let url = text("url")?;
    let location = match local_path_from_url(url) {
        Some(path) => PlaceLocation::Local { path },
        None => PlaceLocation::S3 {
            bucket: BucketName::from_url(url)?,
            credentials: secret(text("credentials")?)?,
        },
    };
    Some(PlaceDeclaration {
        location,
        max_bytes: max_bytes(text("max_bytes")?)?,
    })
}

/// `deployment.expected_replicas` as OPS-2.9 reads it: [`ExpectedReplicas::One`] only for 1. An
/// absent key is not 1 (#372).
fn expected_replicas(table: &Table) -> ExpectedReplicas {
    let declared = table_at(table, "deployment")
        .and_then(|deployment| deployment.get("expected_replicas"))
        .and_then(Value::as_integer);
    if declared == Some(1) {
        ExpectedReplicas::One
    } else {
        ExpectedReplicas::NotOne
    }
}

/// The root key of the start-up of the reference, for the tests of whole configurations: it goes
/// before every table.
#[cfg(test)]
pub const BUSINESS_TIME_ZONE: &str = "business_time_zone = \"America/La_Paz\"\n";

/// The tables of the start-up of the reference, for the tests of whole configurations.
#[cfg(test)]
pub const STARTUP_KEYS: &str = "\n[storage]\nowner_digest_key = \"secret:accipiter_owner_digest_key\"\n\n\
     [storage.durable]\nurl = \"s3://accipiter-durable\"\ncredentials = \"secret:storage_durable\"\n\
     max_bytes = \"200GB\"\n\n[storage.seals]\nurl = \"s3://accipiter-seals\"\n\
     credentials = \"secret:storage_seals\"\nmax_bytes = \"20GB\"\n\n[storage.work]\n\
     url = \"s3://accipiter-work\"\ncredentials = \"secret:storage_work\"\nmax_bytes = \"600GB\"\n\n\
     [storage.local_temp]\npath = \"/var/lib/accipiter/tmp\"\nmax_bytes = \"100GB\"\n\n\
     [receipts]\nsigning_key = \"secret:accipiter_receipt_key\"\n\n[audit]\nretention_days = 1825\n\
     sealed_key = \"secret:accipiter_audit_master_key\"\n\
     seal_signing_key = \"secret:accipiter_audit_seal_key\"\n";

#[cfg(test)]
mod tests;
