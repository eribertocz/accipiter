//! The data request path: stages 2 to 10 of REC-4 for an `accipiter.request` that stage 1
//! already read (REC-1.1).
//!
//! A door receives a request ([`QueryPath::receive`]), identifies its caller
//! ([`QueryPath::identify`], [`QueryPath::require_scopes`]) and hands the request to
//! [`QueryPath::query`]. The core limits it, pins the model and the publication, compiles it,
//! writes its start record and executes it; the door receives a [`ResultStream`] of Arrow batches
//! that ends with the signed receipt or with an explicit error (REC-11). Every rejection is
//! recorded with its exact code (REC-11.1). Stage 6, the cache, is absent before 0.7.0.
//!
//! The status of each request is kept in the work place as it runs, and any replica answers
//! for it ([`QueryPath::request_status`]) and cancels it ([`QueryPath::cancel_request`]); the
//! replica that runs the request reads its cancellation mark (API-6).
//!
//! The administration routes of the model registry go through the core as well
//! ([`QueryPath::administer`]), so that every action is recorded before it is applied
//! (ADM-1.2), and so do the usage and the purge of the cache ([`QueryPath::cache_usage`],
//! [`QueryPath::purge_cache`], CCH-10), and the status of the lanes for an operator
//! ([`QueryPath::replica_status`], LIM-11.4a). So do the session routes ([`QueryPath::session`]), each with its one end record
//! (AUD-2.5); and the discover functions that execute no query ([`QueryPath::discover`]), each
//! with its one end record too (DIS-1.7a), and the functions over the catalog of a user among
//! them ([`QueryPath::catalog`]). So does the document of the receipt keys
//! ([`QueryPath::receipt_keys`], RCP-4.3). So does every read of the audit log
//! ([`QueryPath::read_audit`]), recorded before it is delivered (AUD-2.4), and the verification of
//! a receipt ([`QueryPath::verify_receipt`], RCP-6.2a). So do the auditor and operator levels of a
//! receipt ([`QueryPath::full_receipt`],
//! [`QueryPath::technical_receipt`]), regenerated from the sealed request and recorded before they
//! are delivered (RCP-5.2, RCP-6.6), and the comparison of two requests
//! ([`QueryPath::compare_receipts`], RCP-6.7a).
//!
//! "Values of a field" is a query whose question the core writes ([`QueryPath::field_values`],
//! DIS-5); the freshness of the datasets executes none ([`QueryPath::freshness`], DIS-6),
//! nor do the capabilities ([`QueryPath::capabilities`], DIS-7) or an explanation
//! ([`QueryPath::explain`], DIS-8.1), which has an `audit_read` record.

mod administration;
mod admission;
mod audit_reading;
mod cache;
mod capabilities;
mod catalog;
mod catalog_search;
mod columns;
mod compiling;
mod deliveries;
mod delivery;
mod description;
mod discover;
mod discover_pin;
mod discover_record;
mod explain;
mod failures;
mod freshness;
mod idempotency;
mod identification;
mod in_progress;
mod jobs;
mod kept;
mod outlet;
mod pinning;
mod progress;
mod question;
mod readiness;
mod receipt_comparison;
mod receipt_levels;
mod receipt_verification;
mod records;
mod refusal;
mod replica_status;
mod session_news;
mod session_summary;
mod sessions;
mod sharing;
mod start_record;
mod status;
mod stream;
mod timings;
mod usage;
mod value_search;
mod values;
mod withdrawal;

use std::sync::Arc;
use std::time::Duration;

use accipiter_contracts::RequestId;
use accipiter_contracts::common::Door;
use accipiter_contracts::documents::audit_record::Purpose;
use accipiter_ports::{
    ActiveModels, AdoptedPublications, AuditReader, AuditTrail, CacheAdministration, Catalogs,
    Clock, Compiler, CurrentPublication, DatasetFreshnesses, DiscoverSettings, Executor, Explainer,
    Installation, KeptReceipts, KeySetFailure, ModelAdministration, ModelDescriber, ModelSources,
    ModelVersions, ReadinessProbe, ReceiptIssuer, RequestHistory, RequestIdError, RequestLimits,
    RequestStatuses, ResultCache, Sessions, Spools, UsageCounter, UtcTimestamp, ValueSearches,
    ValuesQuestions,
};

use crate::RequestPath;
use sharing::Sharing;
use timings::{Stage, StageTimings};

pub use administration::{AdminAnswer, AdminReceived, ModelOperation};
pub use audit_reading::{AuditCaller, AuditReadAnswer, AuditReadRequest};
pub use cache::{CachePurge, CacheState};
pub use capabilities::OfferedFunctions;
pub use catalog::{CatalogAsked, CatalogOperation, CatalogReply};
pub use columns::arrow_schema;
pub use discover::{DiscoverChecked, DiscoverFunction, DiscoverReceived};
pub use discover_pin::DiscoverPin;
pub use freshness::Freshness;
pub use in_progress::{ClientLimits, RequestKind, RequestPlace};
pub use jobs::settings::{BatchSettings, ExportSettings, JobSettings, JobTimes, PageSettings};
pub use jobs::{Collected, Collecting, FirstPage, JobCancellation, PageSet};
pub use readiness::{READINESS_INTERVAL, ReadinessWatch};
pub use receipt_comparison::Comparison;
pub use receipt_verification::ReceiptVerdict;
pub use replica_status::ReplicaStatus;
pub use sessions::SessionReceived;
pub use status::{CancelAnswer, DEFAULT_STATUS_RETENTION};
pub use stream::{ResultItem, ResultStream};
pub use withdrawal::DroppedRequest;

/// The components of the data request path, which the program injects (ENG-2.2).
pub struct DataComponents {
    /// The clock (ENG-4.2).
    pub clock: Arc<dyn Clock>,
    /// The limits (stage 3, REC-4.3).
    pub limits: Arc<dyn RequestLimits>,
    /// The active model (stage 4, REC-5.2).
    pub models: Arc<dyn ActiveModels>,
    /// The model registry the administration routes call (ADM-3); the same registry as
    /// `models`, so that an activation is seen at once by this replica (ADM-3.5).
    pub registry: Arc<dyn ModelAdministration>,
    /// The publication offered (stage 4, REC-5.2).
    pub publication: Arc<dyn CurrentPublication>,
    /// The compiler (stage 5, REC-6).
    pub compiler: Arc<dyn Compiler>,
    /// The executors (stage 7, REC-8.1).
    pub executors: Vec<Arc<dyn Executor>>,
    /// The receipt component (stage 8, REC-11.4).
    pub receipts: Arc<dyn ReceiptIssuer>,
    /// The audit log (stage 9, REC-11).
    pub audit: Arc<dyn AuditTrail>,
    /// The reader of the audit log (AUD-8), whose reads are recorded in `audit` first
    /// (AUD-2.4).
    pub audit_reader: Arc<dyn AuditReader>,
    /// Where the receipts of the `arrow` format are kept (API-4.2).
    pub kept_receipts: Arc<dyn KeptReceipts>,
    /// What the detailed levels of a receipt and the comparison read (RCP-5.2a, RCP-6.7a).
    pub regeneration: Regeneration,
    /// Where the status of each request and its cancellation mark are kept (API-6).
    pub statuses: Arc<dyn RequestStatuses>,
    /// The functions of the session routes (SES-3 to SES-5, SES-7.2).
    pub sessions: Arc<dyn Sessions>,
    /// The business time zone, `business_time_zone` of the configuration (REC-2.6).
    pub business_time_zone: String,
    /// The days the audit log is kept, `audit.retention_days` of the configuration (RCP-2.8).
    pub audit_retention_days: std::num::NonZeroU32,
    /// What the discover functions call (DIS).
    pub discover: DiscoverComponents,
    /// The dependencies whose availability `/readyz` reports: the audit log, the signing keys,
    /// the durable storage and the worker processes (API-9.2).
    pub readiness: Vec<Arc<dyn ReadinessProbe>>,
    /// The count of the metrics and fields the queries ask for (DIS-4.4a).
    pub usage: Arc<dyn UsageCounter>,
}

/// What only the discover functions call (DIS).
pub struct DiscoverComponents {
    /// What one identity may ask of a model (DIS-1.1).
    pub describer: Arc<dyn ModelDescriber>,
    /// The catalogs made of it (DIS-2.5).
    pub catalogs: Arc<dyn Catalogs>,
    /// The relations that back each dataset of a model (DIS-6.5).
    pub sources: Arc<dyn ModelSources>,
    /// The fields searchable by value (DIS-9.2).
    pub value_searches: Arc<dyn ValueSearches>,
    /// The question of "values of a field" (DIS-5.3a).
    pub values: Arc<dyn ValuesQuestions>,
    /// The freshness of the datasets (DIS-6).
    pub freshness: Arc<dyn DatasetFreshnesses>,
    /// The explanation of a question (DIS-8.1a).
    pub explainer: Arc<dyn Explainer>,
    /// What the capabilities state of the configuration in force (DIS-7.1).
    pub installation: Installation,
    /// `[discover]` of the configuration (DIS-1.9).
    pub settings: DiscoverSettings,
}

/// What the detailed levels of a receipt and the comparison of two requests read, and only they
/// (RCP-5.2a, RCP-6.7a, AUD-5.3).
pub struct Regeneration {
    /// The records of the kept requests and the decryption of their sealed part.
    pub history: Arc<dyn RequestHistory>,
    /// Every registered model version, which a request is compiled again with (AUD-9.6).
    pub model_versions: Arc<dyn ModelVersions>,
    /// The adopted publications, read again from Mergus, whose catalog state a request is
    /// compiled again with.
    pub adoptions: Arc<dyn AdoptedPublications>,
}

/// A request as a door received it: its identifier, the door and the purpose of its route,
/// known before authentication (AUD-2.2), and the time of the stages it went through, which its
/// end record carries (AUD-3.1).
#[derive(Debug, Clone)]
pub struct Received {
    /// The identifier of the request (REC-3.1).
    pub request_id: RequestId,
    /// The door that received it.
    pub door: Door,
    /// The purpose of its route (AUD-2.1a).
    pub purpose: Purpose,
    /// When it was received, by the injected clock (REC-2.7).
    pub received_at: UtcTimestamp,
    /// The `operationId` of the discover function that runs it as a query, for its records
    /// (DIS-1.7a).
    action: Option<&'static str>,
    /// The time of each stage that started.
    timings: StageTimings,
    /// The network address the door gave at stage 2, by which the rejections of the per-minute
    /// limits are grouped (AUD-2.3).
    origin: std::sync::OnceLock<std::net::IpAddr>,
    /// Where its answer keeps its slot among the simultaneous requests of its user (LIM-4.3), when
    /// it holds a [`RequestPlace`].
    answer_slot: Option<in_progress::AnswerSlot>,
    /// Why it is dropped, if it is before its end.
    dropped: DroppedRequest,
    /// Whether its door can answer it with a job (REC-8.4).
    takes_jobs: bool,
}

impl Received {
    /// Where a door that drops this request before its end says why (LIM-7.3).
    #[must_use]
    pub fn dropped(&self) -> DroppedRequest {
        self.dropped.clone()
    }

    /// The same request, of the same instant, origin and stages, once its function is known, for
    /// a door that learns it after the caller is identified (MCP-2.2b): a function of `purpose`,
    /// whose records name the `operationId` `action`, if one is given.
    #[must_use]
    pub fn to_function(&self, purpose: Purpose, action: Option<&'static str>) -> Self {
        Self {
            purpose,
            action,
            ..self.clone()
        }
    }

    /// As [`Received::to_function`], a request to the discover function `function` (DIS-1.7a).
    #[must_use]
    pub fn to_discover(&self, function: DiscoverFunction) -> DiscoverReceived {
        DiscoverReceived {
            received: self.to_function(Purpose::Discover, Some(function.action())),
            function,
        }
    }

    /// As [`Received::to_function`], a request to the session function whose `operationId` is
    /// `action` (AUD-2.5).
    #[must_use]
    pub fn to_session(&self, action: &'static str) -> SessionReceived {
        SessionReceived {
            received: self.to_function(Purpose::Query, None),
            action,
        }
    }
}

/// The data request path of the core.
pub struct QueryPath {
    identity: Arc<RequestPath>,
    components: Arc<DataComponents>,
    sharing: Arc<Sharing>,
    cache: Option<Arc<dyn CacheAdministration>>,
    spools: Option<Arc<dyn Spools>>,
    places: in_progress::Places,
    readiness: readiness::Readiness,
    deliveries: deliveries::Deliveries,
    jobs: Option<Arc<jobs::Jobs>>,
    idempotency: Option<Arc<idempotency::Idempotency>>,
    status_retention: Duration,
}

impl QueryPath {
    /// The data request path over the first stages of `identity` and the components
    /// `components`.
    #[must_use]
    pub fn new(identity: Arc<RequestPath>, components: DataComponents) -> Self {
        Self {
            identity,
            components: Arc::new(components),
            sharing: Arc::default(),
            cache: None,
            spools: None,
            places: in_progress::Places::new(ClientLimits::default()),
            readiness: readiness::Readiness::default(),
            deliveries: deliveries::Deliveries::default(),
            jobs: None,
            idempotency: None,
            status_retention: DEFAULT_STATUS_RETENTION,
        }
    }

    /// The same path with `cache`: it looks up and stores results in it when it is on (REC-7), and
    /// identical requests share the execution whose result it gathers (REC-9). A path without one
    /// executes every request by itself.
    #[must_use]
    pub fn with_cache(mut self, cache: Arc<dyn ResultCache>) -> Self {
        self.sharing = Arc::new(Sharing::over(cache));
        self
    }

    /// The same path, whose administrator sees and purges the cache through `cache` (CCH-10).
    #[must_use]
    pub fn with_cache_administration(mut self, cache: Arc<dyn CacheAdministration>) -> Self {
        self.cache = Some(cache);
        self
    }

    /// The same path, where the batches a client does not take in time wait in a spool of `spools`
    /// (LIM-7.1). In a path without one, they wait in memory and hold the execution.
    #[must_use]
    pub fn with_spools(mut self, spools: Arc<dyn Spools>) -> Self {
        self.spools = Some(spools);
        self
    }

    /// The same path, whose clients have the limits `limits` in place of those of
    /// [`ClientLimits::default`] (LIM-7.3, LIM-10.1).
    #[must_use]
    pub fn with_client_limits(mut self, limits: ClientLimits) -> Self {
        self.places = in_progress::Places::new(limits);
        self
    }

    /// The clock of the replica, for the time a door measures (ENG-4.2).
    #[must_use]
    pub fn clock(&self) -> Arc<dyn Clock> {
        Arc::clone(&self.components.clock)
    }

    /// Receives a request at `door` for a route of `purpose`: its identifier and the instant it
    /// was received (REC-3.1, REC-2.7).
    ///
    /// # Errors
    ///
    /// [`RequestIdError`] when no identifier can be drawn.
    pub fn receive(&self, door: Door, purpose: Purpose) -> Result<Received, RequestIdError> {
        Ok(self.received(self.identity.start()?, door, purpose))
    }

    /// The request `request_id`, whose identifier the door already drew from
    /// [`RequestPath::start`], received now at `door` for a route of `purpose` (REC-2.7).
    #[must_use]
    pub fn received(&self, request_id: RequestId, door: Door, purpose: Purpose) -> Received {
        Received {
            request_id,
            door,
            purpose,
            received_at: self.components.clock.now_utc(),
            action: None,
            timings: StageTimings::default(),
            origin: std::sync::OnceLock::new(),
            answer_slot: None,
            dropped: DroppedRequest::default(),
            takes_jobs: false,
        }
    }

    /// Runs stage 1 of `received`, the reading and the check of its body, as `read`, and keeps
    /// its time for the end record (AUD-3.1): a door that checks the body itself does it here.
    pub fn read_request<T>(&self, received: &Received, read: impl FnOnce() -> T) -> T {
        let _stage = self.time(received, Stage::Receive);
        read()
    }

    /// Starts timing `stage` of `received` (AUD-3.1).
    fn time(&self, received: &Received, stage: Stage) -> timings::StageTimer {
        received.timings.start(stage, &self.components.clock)
    }

    /// The first stages of the request path, which every route of a door uses (REC-3, REC-4).
    #[must_use]
    pub fn first_stages(&self) -> Arc<RequestPath> {
        Arc::clone(&self.identity)
    }

    /// The JWKS document of the receipt keys, current and previous, from the receipt component
    /// (RCP-4.3). It requires no token (IDN-1.1) and no adopted publication (API-9.2a).
    ///
    /// # Errors
    ///
    /// [`KeySetFailure`] when the document cannot be built.
    pub async fn receipt_keys(&self) -> Result<String, KeySetFailure> {
        self.components.receipts.key_set().await
    }
}
