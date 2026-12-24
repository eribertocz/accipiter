//! The real components and the test implementations of the end-to-end test of a pinned
//! session that are not about sessions: the places, the worker processes' doubles, the limits,
//! the identity and the total of a result.

#![allow(dead_code, reason = "the test uses only part of the helpers")]

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::num::NonZeroU64;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use accipiter_core::{
    AccessToken, EventSink, IdentityRecord, ProofContext, ResultItem, TokenValidator,
    ValidatedIdentity,
};
use accipiter_executor_duckdb::{
    DirectoryNotPrivate, PrivateDirectoryCheck, SecretText, SourceKeys,
};
use accipiter_limits::{LaneLimits, Limits};
use accipiter_ports::{
    ByteSize, CatalogDocuments, Clock, Identity, IdentityRejection, IssuerId, Lane,
    ModelCompatibility, PortFuture, Scope, Subject, SystemClock, TimeZoneNames,
    TimeZonesUnavailable, UserType, UtcTimestamp,
};
use accipiter_storage::places::{
    LocalDeclaration, MaxBytes, PlaceDeclaration, PlaceLocation, Places, StorageDeclaration,
};
use accipiter_storage::secrets::SecretReader;
use arrow::array::Int64Array;
use arrow::compute::cast;
use arrow::datatypes::DataType;

/// No count of the use: these tests search nothing.
pub struct NoUsage;

impl accipiter_ports::UsageCounter for NoUsage {
    fn count(&self, _metrics: &[String], _dimensions: &[String]) {}
}

pub fn block_on<F: std::future::Future>(future: F) -> F::Output {
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap()
        .block_on(future)
}

/// The `physical` Mergus gives the `DuckLake` table `name`: `<name>__<8 hexadecimal digits>`
/// (MG-REQ-1201.2, TST-3.5).
pub fn physical(name: &str) -> String {
    format!("{name}__4f6c20f8")
}

/// The statements that store each table of `names`, created under that name in the default
/// database, as Mergus stores it: one identifier with dots, its `physical`, in the default schema
/// of the catalog (EXD-4.1b).
pub fn store_as_mergus(names: &[&str]) -> String {
    names.iter().fold(String::new(), |script, name| {
        let physical = physical(name);
        format!("{script}CREATE TABLE main.\"{physical}\" AS FROM {name};\nDROP TABLE {name};\n")
    })
}

pub fn new_directory(root: &Path, name: &str) -> PathBuf {
    let path = root.join(name);
    fs::create_dir_all(&path).unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(&path, fs::Permissions::from_mode(0o700)).unwrap();
    }
    path
}

/// The places of the replica, all local, for the whole test.
pub fn places(root: &Path) -> &'static Places {
    let local = |name: &str| PlaceDeclaration {
        location: PlaceLocation::Local {
            path: new_directory(root, name),
        },
        max_bytes: MaxBytes::new(1 << 26).unwrap(),
    };
    let declaration = StorageDeclaration {
        s3: None,
        durable: local("durable"),
        durable_expiry: None,
        seals: local("seals"),
        work: local("work"),
        local_temporary: LocalDeclaration {
            path: new_directory(root, "local_temp"),
            max_bytes: MaxBytes::new(1 << 26).unwrap(),
        },
        seals_copy: None,
    };
    let secrets = SecretReader::open(new_directory(root, "secrets")).unwrap();
    let clock: Arc<dyn Clock> = Arc::new(SystemClock::new());
    Box::leak(Box::new(
        block_on(Places::open(&declaration, &secrets, clock)).unwrap(),
    ))
}

#[derive(Debug)]
pub struct Directories;

impl PrivateDirectoryCheck for Directories {
    fn create(&self, path: &Path) -> Result<(), DirectoryNotPrivate> {
        fs::create_dir_all(path).map_err(|_| DirectoryNotPrivate)
    }

    fn check(&self, _path: &Path) -> Result<(), DirectoryNotPrivate> {
        Ok(())
    }
}

#[derive(Debug)]
pub struct NoKeys;

impl SourceKeys for NoKeys {
    fn encryption_key(&self, _physical: &str) -> Option<SecretText> {
        None
    }
}

/// Validates no token: this test hands the identity to the core directly.
pub struct NoTokens;

impl TokenValidator for NoTokens {
    fn validate(
        &self,
        _token: &AccessToken,
        _proof: Option<&ProofContext>,
        _now: UtcTimestamp,
    ) -> Result<ValidatedIdentity, IdentityRejection> {
        Err(IdentityRejection::SignatureInvalid)
    }
}

pub struct Ignored;

impl EventSink for Ignored {
    fn record(&self, _record: &IdentityRecord) {}
}

/// The time zones of the test (SES-3.3).
pub struct Zones;

impl TimeZoneNames for Zones {
    fn names(&self) -> PortFuture<'_, Result<BTreeSet<String>, TimeZonesUnavailable>> {
        Box::pin(async { Ok(BTreeSet::from(["UTC".to_owned()])) })
    }
}

/// Every model is compatible: no session of the test is in the past (SES-4.4).
pub struct Compatible;

impl ModelCompatibility for Compatible {
    fn is_compatible(&self, _model: &[u8], _catalog: &CatalogDocuments) -> bool {
        true
    }
}

pub fn analyst() -> Identity {
    Identity {
        issuer_id: IssuerId::new("company".to_owned()).unwrap(),
        subject: Subject::new("analyst-1".to_owned()).unwrap(),
        user_type: UserType::Internal,
        lane: Lane::new("screen".to_owned()),
        scopes: BTreeSet::from([Scope::Query]),
        roles: BTreeSet::from(["analyst".to_owned()]),
        attributes: BTreeMap::new(),
        actor: None,
        token_id: None,
        expires_at: UtcTimestamp::from_unix_nanoseconds(i128::from(i64::MAX)),
    }
}

pub fn limits((requests_per_minute, concurrent_requests): (u64, u64)) -> Limits {
    let lane = LaneLimits {
        timeout: Duration::from_secs(30),
        max_rows: 1_000,
        max_result_bytes: ByteSize::new(1 << 20),
        requests_per_minute: NonZeroU64::new(requests_per_minute).unwrap(),
        concurrent_requests: NonZeroU64::new(concurrent_requests).unwrap(),
        worker_memory: ByteSize::new(256 << 20),
        worker_temp: ByteSize::new(64 << 20),
    };
    Limits::new(lane, Arc::new(SystemClock::new()))
}

/// The sum of the one column of the result, whatever integer width the engine gives it.
pub fn total(items: &[ResultItem]) -> i128 {
    items
        .iter()
        .filter_map(|item| match item {
            ResultItem::Batch(batch) => Some(batch.column(0).clone()),
            _ => None,
        })
        .map(|column| {
            let column = cast(&column, &DataType::Int64).unwrap();
            let values = column.as_any().downcast_ref::<Int64Array>().unwrap();
            values.iter().flatten().map(i128::from).sum::<i128>()
        })
        .sum()
}

/// No alarm of the audit log is kept: these tests read no audit log.
pub struct NoAuditAlarms;

impl accipiter_audit::AuditMonitor for NoAuditAlarms {
    fn integrity_broken(&self) {}
    fn expiry_failed(&self) {}
    fn expiry_recovered(&self) {}
}

/// The reader of the audit log over `places` (AUD-8).
pub fn audit_reader(
    places: &'static accipiter_storage::places::Places,
) -> Arc<dyn accipiter_core::interfaces::AuditReader> {
    Arc::new(accipiter_audit::AuditReading::new(
        places.durable(),
        places.seals(),
        Arc::new(NoAuditAlarms),
    ))
}

/// What the detailed levels of a receipt read over `places` (RCP-5.2a): the audit log, whose
/// sealed parts open with the master key of the tests, the model versions `model_versions` and
/// the adopted publications `adoptions`.
pub fn regeneration(
    places: &'static accipiter_storage::places::Places,
    model_versions: Arc<dyn accipiter_core::interfaces::ModelVersions>,
    adoptions: Arc<dyn accipiter_core::interfaces::AdoptedPublications>,
) -> accipiter_core::Regeneration {
    let sealing = accipiter_audit::Sealing::new(
        accipiter_audit::MasterKey::new([0x5a; 32]),
        Arc::new(accipiter_core::SystemRandomness::new()),
    );
    let reader = accipiter_audit::AuditReading::new(
        places.durable(),
        places.seals(),
        Arc::new(NoAuditAlarms),
    );
    accipiter_core::Regeneration {
        history: Arc::new(reader.with_sealing(sealing)),
        model_versions,
        adoptions,
    }
}
