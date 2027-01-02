//! The interfaces between the core and each component, plus the clock and randomness.
//!
//! This crate holds the clock and randomness (ENG-2.7, ENG-4.2) and the generation of request
//! identifiers from them (REC-3.1), the interface of the identity component (IDN-5) and the
//! sink of its rejections and events (IDN-11.9), and the test issuer of development mode
//! (IDN-12), the storage interface the components write through (ENG-2.7, OPS-2.3), and the
//! check that a directory is private (TEC-1.7, EXD-3.5). The interface of each other component
//! is added by the issue that implements that component: so far, the limits (LIM-1, LIM-4,
//! LIM-5, LIM-6, LIM-9). It also holds the adopted data publication the request path reads (SES-6.2, REC-5.3)
//! and the read-only store of the Mergus catalog and the list of adopted publications (SES-6.6),
//! and the model registry with the content of every registered version (SES-6.7), with the
//! active model the request path and the door read (ADM-3). It also holds the events the audit
//! component records (AUD-2.1) and the cancellation of an execution (EXD-6.3), and the
//! interfaces of the rest of the request path (REC-4): what stage 4 pins, the compiler, the
//! executors, the receipt component and the audit log; and the kept receipts
//! (RCP-5.1, API-4.2), and the statuses of the requests with their cancellation marks (API-6), and
//! the dependencies whose availability `/readyz` reports (API-9.2); and what the compiler says of
//! a model or of a question without executing anything (DIS-1.1, DIS-8.1a). It also holds the
//! limits of the discover functions (DIS-1.9), what the component of the catalog computes for
//! them (DIS-2 to DIS-6, DIS-8.2), the count of what the queries ask for (DIS-4.4a) and the
//! result cache of a replica (CCH, REC-7), the spool of a streamed delivery (LIM-7), the store of
//! the jobs and of their results (JOB-1.4a) and the idempotency keys (REC-10).
//!
//! A request identifier comes from the injected clock and randomness, so the same clock and the
//! same randomness give the same identifier (REC-3.1, ENG-4.1):
//!
//! ```
//! use accipiter_ports::{SeededRandomness, TestClock, UtcTimestamp, generate_request_id};
//!
//! let clock = TestClock::new(UtcTimestamp::from_unix_nanoseconds(1_800_000_000_000_000_000));
//! let first = generate_request_id(&clock, &SeededRandomness::new(7)).unwrap();
//! let again = generate_request_id(&clock, &SeededRandomness::new(7)).unwrap();
//! assert_eq!(first, again);
//! ```

#![forbid(unsafe_code)]

mod audit;
mod cache;
mod cancellation;
mod catalog;
mod clock;
mod compilation;
mod description;
mod discover;
mod execution;
mod field_privacy;
mod idempotency;
mod identity;
mod jobs;
mod kept_receipts;
mod limits;
mod model_registry;
mod owner_digest;
mod pinning;
mod port_future;
mod private_directory;
mod publication;
mod randomness;
mod readiness;
mod receipt;
mod request_id;
mod request_status;
mod session;
mod spool;
mod storage;
mod usage;
mod value_search;

pub use audit::{
    AdminAction, AlarmChange, AlarmEvent, Asked, AskedFilter, AuditError, AuditEvent, AuditRange,
    AuditRead, AuditReadError, AuditReader, AuditTrail, AuditWait, CancelledBy, DiscoverEnd,
    Discrepancy, DiscrepancyKind, FilterValue, Form, GroupedRejection, IssuerChange,
    IssuerChangeKind, KeptRequest, MinePage, MineRequest, OutcomeStatus, PAGE_LIMIT_DEFAULT,
    PAGE_LIMIT_MAX, PageLimit, PageRequest, Pinned, Plan, ReadAction, RecordPosition,
    RecordedIdentity, RecordedPurge, RecordedUser, RejectionOrigin, RequestContext, RequestEnd,
    RequestHistory, RequestStart, ResultSummary, ScopeChanges, SealedContent, SearchFilter,
    SearchPage, SearchRequest, SecurityContext, SecurityRecord, SessionEnd, SessionRequests,
    Status, SystemAction, SystemEvent, SystemWait, TimestampEntry, TimestampReport, USAGE_DAYS_MAX,
    UsageCounts, UsageDays, UsageEntry, UtcDay, Verification, parse_instant,
};
pub use cache::{
    CacheAdministration, CacheMark, CacheMonitor, CachePartition, CacheUsage, CachedResult,
    CatalogUnread, DataVersion, DataVersions, GatheredBatch, Markers, MemoryHold, MemoryUsage,
    PublicationVersions, PurgeFailure, PurgeRange, PurgeWatch, Purged, ReadVersions, ResultCache,
    ResultFacts, ResultGathering, ResultKey, SharedUsage, TierCount, Withdrawal, WithdrawalWatch,
};
pub use cancellation::Cancellation;
pub use catalog::{
    CatalogKey, CatalogOutcome, CatalogPage, CatalogPageRequest, CatalogRefusal, CatalogSearch,
    CatalogView, Catalogs, KnownVersions, UserCatalog,
};
pub use clock::{Clock, MonotonicInstant, SystemClock, TestClock, UtcTimestamp};
pub use compilation::{
    ColumnMeaning, CompileDiagnostic, CompileFailure, CompileRequest, CompiledPlan, Compiler,
    PlanDetail, PlanDocument, PlanFacts, PlanParameter, PlanVersions, ResultColumn,
};
pub use description::{
    CompilerDocument, DescribeAnswer, DescribeFailure, DescribeRequest, DescribedModel, Explainer,
    ModelDescriber, ModelDescription,
};
pub use discover::{
    DatasetFreshness, DatasetFreshnesses, DatasetSources, DeclaredFields, DiscoverSettings,
    FreshnessStatus, Installation, InvalidFields, ModelSources, ValuesAsked, ValuesQuestions,
    ValuesRefusal,
};
pub use execution::{EngineDetail, Execution, ExecutionFailure, Executor};
pub use field_privacy::{FieldPrivacy, ModelPrivacy, PersonalMarks};
pub use idempotency::{Claimed, IdempotencyKeys, KeptKey, KeyClaim, KeyOwner, KeyStage};
pub use identity::{
    AccessToken, DevelopmentIssueFailed, DevelopmentRequestInvalid, DevelopmentToken,
    DevelopmentTokenIssuer, DevelopmentTokenRequest, DroppedScope, EventSink, Identity,
    IdentityRecord, IdentityRejection, IssuerId, Lane, NameError, ProofContext, REGISTERED_CLAIMS,
    Scope, ScopeInsufficient, SecurityEvent, Subject, TokenScheme, TokenValidator, UserType,
    ValidatedIdentity,
};
pub use jobs::{
    ExportFormat, FoundJob, JobPhase, JobPin, JobPlace, JobRecord, JobRequest, JobRun, JobStore,
    JobWork, Segment, StoredResult,
};
pub use kept_receipts::{KeptReceipts, ReceiptOwner};
pub use limits::{
    AskedTurn, ByteSize, CONCURRENCY_RETRY_AFTER_SECONDS, CircuitChange, CircuitStatus,
    ConcurrencySlot, Consumption, ExecutionLimits, ExecutionTurn, LaneStatus, LimitRejection,
    LimitedUser, LimitsMonitor, LimitsReading, LimitsStatus, MemoryBudget, PlanLimits, QueuedTurn,
    RequestLimits, ResultByteCount, SourceAnswer, UserLimits, UserStanding,
};
pub use model_registry::{
    Activation, ActiveModel, ActiveModelState, Administrator, ModelAdministration, ModelDiagnostic,
    ModelEntry, ModelRegistry, ModelRegistryError, ModelStatus, ModelVersion, ModelVersions,
    Registration,
};
pub use owner_digest::OwnerDigests;
pub use pinning::{ActiveModels, CurrentPublication};
pub use port_future::PortFuture;
pub use private_directory::{DirectoryNotPrivate, PrivateDirectoryCheck};
pub use publication::{
    AdoptedPublication, AdoptedPublications, AdoptionEntry, AdoptionLookupError, CatalogDocuments,
    ListedPublication, ManifestId, PersonalColumns, PinKind, PublicationManifest, PublicationState,
    PublishedCatalog, PublishedTable, TableHealth, TableName, TablePin, TableVersion,
    fresh_seconds,
};
pub use randomness::{Randomness, RandomnessError, SeededRandomness, SystemRandomness};
pub use readiness::ReadinessProbe;
pub use receipt::{
    AuditLink, EXPORTED_RECEIPT, FingerprintFailure, InvalidReceipt, KeySetFailure, KeyStanding,
    ReceiptCheck, ReceiptFacts, ReceiptFailure, ReceiptIssuer, ResultFingerprinter,
    SessionSummaryFacts, ValidReceipt, VerifyFailure, VerifyNotice,
};
pub use request_id::{RequestIdError, generate_request_id};
pub use request_status::{
    FoundStatus, Ownership, RequestOutcome, RequestOwner, RequestState, RequestStatus,
    RequestStatuses,
};
pub use session::{
    ModelCompatibility, PinRefusal, RequestedPin, SessionAnswer, SessionNews, SessionOperation,
    SessionPin, SessionRecord, SessionRefusal, SessionReply, Sessions, TimeZoneNames,
    TimeZonesUnavailable,
};
pub use spool::{Spool, Spools};
pub use storage::{
    ConditionalWrite, DatedEntry, DatedWorkStore, DurableExpiryStore, ObjectContent, ObjectEntry,
    ObjectForm, ObjectKey, ObjectStore, OpenedObject, ReadOnlyStore, SharedStore, StoreError,
    StoreRoom, StoredObject, Version, WorkStore,
};
pub use usage::UsageCounter;
pub use value_search::{
    FieldValueList, SearchedField, SearchedFields, SearchedValue, ValueSearchScope, ValueSearches,
};
