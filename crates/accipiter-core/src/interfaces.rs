//! The interfaces of the components of the data request path and the types their methods
//! take, re-exported so that whoever wires a [`QueryPath`](crate::QueryPath) depends only on the
//! core (ENG-2.2, ENG-2.3): the program, and the test implementations of a door.

pub use accipiter_ports::{
    ActiveModel, ActiveModelState, ActiveModels, AdoptedPublication, AuditError, AuditEvent,
    AuditTrail, ByteSize, CatalogDocuments, ColumnMeaning, CompileFailure, CompileRequest,
    CompiledPlan, Compiler, ConcurrencySlot, CurrentPublication, Execution, ExecutionFailure,
    ExecutionLimits, Executor, FingerprintFailure, KeptReceipts, LimitRejection, LimitedUser,
    ManifestId, ModelRegistryError, ModelVersion, PlanDocument, PlanFacts, PlanLimits,
    PortFuture, PublicationState, ReceiptFacts, ReceiptFailure, ReceiptIssuer, ReceiptOwner,
    RecordPosition, RequestEnd, RequestLimits, ResultColumn, ResultFingerprinter, Status,
    StoreError,
};
