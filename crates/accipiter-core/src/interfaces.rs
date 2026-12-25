//! The interfaces of the components of the data request path and the types their methods
//! take, re-exported so that whoever wires a [`QueryPath`](crate::QueryPath) depends only on the
//! core (ENG-2.2, ENG-2.3): the program, and the test implementations of a door.

pub use accipiter_ports::{
    Activation, ActiveModel, ActiveModelState, ActiveModels, AdminAction, Administrator,
    AdoptedPublication, AdoptedPublications, AdoptionEntry, AdoptionLookupError, AskedTurn,
    AuditError, AuditEvent, AuditLink, AuditRange, AuditReadError, AuditReader, AuditTrail,
    ByteSize, CacheAdministration, CacheMark, CachePartition, CacheUsage, CachedResult,
    CancelledBy, CatalogDocuments, CatalogKey, CatalogOutcome, CatalogPage, CatalogPageRequest,
    CatalogRefusal, CatalogSearch, Catalogs, ColumnMeaning, CompileFailure, CompileRequest,
    CompiledPlan, Compiler, CompilerDocument, ConcurrencySlot, Consumption, CurrentPublication,
    DataVersion, DataVersions, DatasetFreshness, DatasetFreshnesses, DatasetSources,
    DescribeAnswer, DescribeFailure, DescribeRequest, DescribedModel, DiscoverEnd,
    DiscoverSettings, Execution, ExecutionFailure, ExecutionLimits, ExecutionTurn, Executor,
    Explainer, FieldValueList, FingerprintFailure, FoundStatus, FreshnessStatus, GatheredBatch,
    Installation, InvalidReceipt, KeptReceipts, KeptRequest, KeySetFailure, KeyStanding,
    LimitRejection, LimitedUser, ListedPublication, ManifestId, MemoryHold, MemoryUsage, MinePage,
    MineRequest, ModelAdministration, ModelDescriber, ModelDescription, ModelDiagnostic,
    ModelEntry, ModelRegistryError, ModelSources, ModelStatus, ModelVersion, ModelVersions,
    Ownership, PinRefusal, Pinned, PlanDetail, PlanDocument, PlanFacts, PlanLimits, PlanParameter,
    PlanVersions, PortFuture, PublicationManifest, PublicationState, PublishedCatalog,
    PublishedTable, PurgeFailure, PurgeRange, Purged, QueuedTurn, ReadAction, ReadVersions,
    ReadinessProbe, ReceiptCheck, ReceiptFacts, ReceiptFailure, ReceiptIssuer, ReceiptOwner,
    RecordPosition, RecordedPurge, Registration, RequestEnd, RequestHistory, RequestLimits,
    RequestOwner, RequestStatuses, RequestedPin, ResultCache, ResultColumn, ResultFacts,
    ResultFingerprinter, ResultGathering, ResultKey, SealedContent, SearchPage, SearchRequest,
    SearchedField, SearchedFields, SearchedValue, SecurityContext, SessionAnswer, SessionEnd,
    SessionNews, SessionOperation, SessionPin, SessionRecord, SessionRefusal, SessionReply,
    SessionRequests, SessionSummaryFacts, Sessions, SharedUsage, SourceAnswer, Status, StoreError,
    TierCount, UsageCounter, UsageCounts, UsageDays, UserCatalog, UserLimits, UserStanding,
    ValidReceipt, ValueSearchScope, ValueSearches, ValuesAsked, ValuesQuestions, ValuesRefusal,
    Verification, VerifyFailure, VerifyNotice,
};
