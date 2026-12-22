//! The interfaces of the components of the data request path and the types their methods
//! take, re-exported so that whoever wires a [`QueryPath`](crate::QueryPath) depends only on the
//! core (ENG-2.2, ENG-2.3): the program, and the test implementations of a door.

pub use accipiter_ports::{
    Activation, ActiveModel, ActiveModelState, ActiveModels, AdminAction, Administrator,
    AdoptedPublication, AuditError, AuditEvent, AuditLink, AuditRange, AuditReadError, AuditReader,
    AuditTrail, ByteSize, CancelledBy, CatalogDocuments, ColumnMeaning, CompileFailure,
    CompileRequest, CompiledPlan, Compiler, ConcurrencySlot, CurrentPublication, Execution,
    ExecutionFailure, ExecutionLimits, Executor, FingerprintFailure, FoundStatus, InvalidReceipt,
    KeptReceipts, KeySetFailure, KeyStanding, LimitRejection, LimitedUser, ManifestId, MinePage,
    MineRequest, ModelAdministration, ModelDiagnostic, ModelEntry, ModelRegistryError, ModelStatus,
    ModelVersion, Ownership, PinRefusal, Pinned, PlanDocument, PlanFacts, PlanLimits, PortFuture,
    PublicationManifest, PublicationState, PublishedCatalog, PublishedTable, ReadinessProbe,
    ReceiptCheck, ReceiptFacts, ReceiptFailure, ReceiptIssuer, ReceiptOwner, RecordPosition,
    Registration, RequestEnd, RequestLimits, RequestOwner, RequestStatuses, RequestedPin,
    ResultColumn, ResultFingerprinter, SearchPage, SearchRequest, SessionAnswer, SessionEnd,
    SessionNews, SessionOperation, SessionPin, SessionRecord, SessionRefusal, SessionReply,
    Sessions, Status, StoreError, UsageCounts, UsageDays, ValidReceipt, Verification,
    VerifyFailure, VerifyNotice,
};
