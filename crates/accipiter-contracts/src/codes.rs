//! The error codes that the code emits (ERR-1.1, `spec/reference/error-codes.md`).
//!
//! Six types keep the codes apart (ENG-3.8):
//!
//! - [`ErrorCode`]: the codes a client may receive, each with its class (ERR-3, ERR-3.5) and
//!   fixed message (ERR-1.5, ERR-1.10). Only these build an [`crate::failure::AccipiterError`].
//! - [`IdentityCause`]: the exact identity codes that only the audit log receives (IDN-11.4).
//!   They have no message, and the client sees each of them as [`ErrorCode::IdnTokenInvalid`].
//! - [`TicketCause`]: the exact causes of an invalid session ticket that only the audit log
//!   receives (SES-2.6). They have no message, and the client sees each of them as
//!   [`ErrorCode::SesTicketInvalid`].
//! - [`ExecutionCode`]: the Menura `REXE` codes that Accipiter's own executor raises (ERR-1.3).
//!   They keep their Menura text and carry the fixed message and class of the ERR-1.3 table.
//! - [`StartupCode`]: the codes that stop Accipiter from starting. They are only events, never
//!   reach a client and carry only their fixed message (ERR-1.10).
//! - [`AlarmCode`]: the codes that raise an alarm (class "Alarm" of the registry). They never
//!   reach a client either: what a client sees afterwards is the code of its own failure.

use crate::documents::error::ErrorClass;

mod alarm;
mod execution;

pub use alarm::AlarmCode;
pub use execution::{COMPILATION_CLASS, ExecutionCode, RUNTIME_CLASS, RUNTIME_MESSAGE};

/// Declares [`ErrorCode`] from one line per code: variant, text, class and fixed message.
macro_rules! client_codes {
    ($($variant:ident => $text:literal, $class:ident, $message:literal;)*) => {
        /// A code a client may receive, with its class and its fixed message.
        #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
        pub enum ErrorCode {
            $(
                #[doc = concat!("`", $text, "`: ", $message)]
                $variant,
            )*
        }

        impl ErrorCode {
            /// Every code, in the order of the ERR-1.10 table.
            pub const ALL: &'static [Self] = &[$(Self::$variant),*];

            /// The text of the code, as the registry writes it.
            #[must_use]
            pub const fn text(self) -> &'static str {
                match self {
                    $(Self::$variant => $text,)*
                }
            }

            /// The class of the code (ERR-3; ERR-3.5 for a code whose table gives a status).
            #[must_use]
            pub const fn class(self) -> ErrorClass {
                match self {
                    $(Self::$variant => ErrorClass::$class,)*
                }
            }

            /// The fixed English message of the code (ERR-1.5, ERR-1.10).
            #[must_use]
            pub const fn message(self) -> &'static str {
                match self {
                    $(Self::$variant => $message,)*
                }
            }
        }
    };
}

client_codes! {
    AdmConfigInvalid => "ACC_ADM_CONFIG_INVALID", InvalidRequest,
        "The configuration is invalid.";
    AdmUsageInvalid => "ACC_ADM_USAGE_INVALID", InvalidRequest,
        "The command line is invalid.";
    NotYetAvailable => "ACC_NOT_YET_AVAILABLE", NotImplemented,
        "This function is not available in this version.";
    Internal => "ACC_INTERNAL", Internal,
        "An unexpected error occurred.";
    ApiUnknownParameter => "ACC_API_UNKNOWN_PARAMETER", InvalidRequest,
        "The request has an unknown parameter.";
    ApiUnsupportedMediaType => "ACC_API_UNSUPPORTED_MEDIA_TYPE", InvalidRequest,
        "The request body must be application/json in UTF-8.";
    ApiOriginNotAllowed => "ACC_API_ORIGIN_NOT_ALLOWED", Forbidden,
        "The origin of the request is not allowed.";
    McpOriginNotAllowed => "ACC_MCP_ORIGIN_NOT_ALLOWED", Forbidden,
        "The origin of the request is not allowed.";
    ApiNotFound => "ACC_API_NOT_FOUND", NotFound,
        "The path does not exist.";
    ApiMethodNotAllowed => "ACC_API_METHOD_NOT_ALLOWED", InvalidRequest,
        "The method is not allowed for this path.";
    IdnTokenMissing => "ACC_IDN_TOKEN_MISSING", Unauthenticated,
        "An access token is required.";
    IdnTokenInvalid => "ACC_IDN_TOKEN_INVALID", Unauthenticated,
        "The access token is not valid.";
    IdnScopeInsufficient => "ACC_IDN_SCOPE_INSUFFICIENT", Forbidden,
        "The access token does not have the required scope.";
    IdnTooManyFailures => "ACC_IDN_TOO_MANY_FAILURES", RateLimited,
        "Too many invalid access tokens. Try again later.";
    IdnDevRequestInvalid => "ACC_IDN_DEV_REQUEST_INVALID", InvalidRequest,
        "The request for a development token is invalid.";
    RecRequestTooLarge => "ACC_REC_REQUEST_TOO_LARGE", TooLarge,
        "The request is too large.";
    RecRequestMalformed => "ACC_REC_REQUEST_MALFORMED", InvalidRequest,
        "The request is malformed.";
    RecQueryOrSql => "ACC_REC_QUERY_OR_SQL", InvalidRequest,
        "The request must contain exactly one of query and sql.";
    RecResultFormatTooLarge => "ACC_REC_RESULT_FORMAT_TOO_LARGE", ResultLimit,
        "The result is too large for the json format; use arrow.";
    RecResultSchemaMismatch => "ACC_REC_RESULT_SCHEMA_MISMATCH", Internal,
        "The result does not match the plan.";
    RecNoActiveModel => "ACC_REC_NO_ACTIVE_MODEL", Unavailable,
        "No model is active.";
    RecNoDataPublication => "ACC_REC_NO_DATA_PUBLICATION", Unavailable,
        "No data publication is available.";
    RecNoExecutor => "ACC_REC_NO_EXECUTOR", Unavailable,
        "No executor is available for the data source.";
    RecCancelled => "ACC_REC_CANCELLED", Cancelled,
        "The request was cancelled.";
    ApiNotAcceptable => "ACC_API_NOT_ACCEPTABLE", InvalidRequest,
        "The requested media type cannot be produced.";
    AudRangeRequired => "ACC_AUD_RANGE_REQUIRED", InvalidRequest,
        "Give a valid time range.";
    AudSearchInvalid => "ACC_AUD_SEARCH_INVALID", InvalidRequest,
        "The search of the audit log is not valid.";
    AudUnavailable => "ACC_AUD_UNAVAILABLE", Unavailable,
        "The audit log is unavailable. Try again later.";
    RcpSigningUnavailable => "ACC_RCP_SIGNING_UNAVAILABLE", Unavailable,
        "The receipt signing key is unavailable. Try again later.";
    LimRate => "ACC_LIM_RATE", RateLimited,
        "Too many requests. Try again later.";
    LimConcurrency => "ACC_LIM_CONCURRENCY", RateLimited,
        "Too many requests at the same time. Try again later.";
    LimResultBytes => "ACC_LIM_RESULT_BYTES", ResultLimit,
        "The result exceeds the maximum size.";
    LimQuota => "ACC_LIM_QUOTA", RateLimited,
        "The daily quota is exhausted. Try again after it resets.";
    LimQueueFull => "ACC_LIM_QUEUE_FULL", RateLimited,
        "Too many requests are waiting. Try again later.";
    LimQueueTimeout => "ACC_LIM_QUEUE_TIMEOUT", RateLimited,
        "The request waited too long for its turn. Try again later.";
    LimSlowClient => "ACC_LIM_SLOW_CLIENT", Cancelled,
        "The client did not read the response in time.";
    LimOverloaded => "ACC_LIM_OVERLOADED", Unavailable,
        "The service is busy. Try again later.";
    LimSourceCircuitOpen => "ACC_LIM_SOURCE_CIRCUIT_OPEN", Unavailable,
        "The data is temporarily unavailable. Try again later.";
    OpsStorageFull => "ACC_OPS_STORAGE_FULL", Unavailable,
        "Storage is full. Try again later.";
    OpsStorageUnavailable => "ACC_OPS_STORAGE_UNAVAILABLE", Unavailable,
        "Storage is unavailable. Try again later.";
    ExdWorkerLost => "ACC_EXD_WORKER_LOST", Internal,
        "The query worker stopped unexpectedly.";
    ExdEngineError => "ACC_EXD_ENGINE_ERROR", Internal,
        "The data store failed to run the query.";
    ExdNotAQuery => "ACC_EXD_NOT_A_QUERY", Internal,
        "The plan is not a read-only query.";
    ExdParameterType => "ACC_EXD_PARAMETER_TYPE", Internal,
        "A parameter of the plan has an unsupported type.";
    ExdPinKindUnsupported => "ACC_EXD_PIN_KIND_UNSUPPORTED", Unavailable,
        "This version cannot read a table of the query.";
    ExdResourcesExceeded => "ACC_EXD_RESOURCES_EXCEEDED", ResultLimit,
        "The query exceeded the resources of its lane.";
    ExdSourceUnavailable => "ACC_EXD_SOURCE_UNAVAILABLE", Unavailable,
        "A data source is unavailable. Try again later.";
    ExdSourceEngineMismatch => "ACC_EXD_SOURCE_ENGINE_MISMATCH", Unavailable,
        "A data source is not of the declared type. Try again later.";
    ExdVersionExpired => "ACC_EXD_VERSION_EXPIRED", Gone,
        "The data version of this publication is no longer available.";
    AdmModelInvalid => "ACC_ADM_MODEL_INVALID", InvalidRequest,
        "The model is invalid.";
    AdmModelIncompatible => "ACC_ADM_MODEL_INCOMPATIBLE", Conflict,
        "The model is not compatible with the active data publication.";
    AdmSecondApproverRequired => "ACC_ADM_SECOND_APPROVER_REQUIRED", Conflict,
        "A second approver is required.";
    AdmModelNotProposed => "ACC_ADM_MODEL_NOT_PROPOSED", Conflict,
        "The model version has not been proposed.";
    AdmModelNotFound => "ACC_ADM_MODEL_NOT_FOUND", NotFound,
        "The model version does not exist.";
    AdmModelActivationConflict => "ACC_ADM_MODEL_ACTIVATION_CONFLICT", Conflict,
        "Another change of the active model happened at the same time. Try again.";
    AdmModelRequestInvalid => "ACC_ADM_MODEL_REQUEST_INVALID", InvalidRequest,
        "The model registration request is invalid.";
    RcpNotFound => "ACC_RCP_NOT_FOUND", NotFound,
        "The receipt does not exist.";
    RcpMalformed => "ACC_RCP_MALFORMED", InvalidRequest,
        "The receipt or the request about receipts is malformed.";
    RcpRegenerationMismatch => "ACC_RCP_REGENERATION_MISMATCH", Internal,
        "The receipt detail could not be regenerated faithfully.";
    RcpRegenerationUnavailable => "ACC_RCP_REGENERATION_UNAVAILABLE", Unavailable,
        "The receipt detail cannot be regenerated now. Try again later.";
    RecRequestNotFound => "ACC_REC_REQUEST_NOT_FOUND", NotFound,
        "The request does not exist.";
    RecSessionConflict => "ACC_REC_SESSION_CONFLICT", InvalidRequest,
        "The reference time or time zone of the request differs from that of its session.";
    SesTicketInvalid => "ACC_SES_TICKET_INVALID", InvalidRequest,
        "The session ticket is not valid.";
    SesExpired => "ACC_SES_EXPIRED", Gone,
        "The session has expired. Renew it or open a new one.";
    SesUnavailable => "ACC_SES_UNAVAILABLE", Unavailable,
        "The state of sessions cannot be checked right now. Try again later.";
    SesTimeZoneUnknown => "ACC_SES_TIME_ZONE_UNKNOWN", InvalidRequest,
        "The time zone is unknown.";
    SesTimeZoneNotAllowed => "ACC_SES_TIME_ZONE_NOT_ALLOWED", InvalidRequest,
        "This deployment does not allow choosing the time zone.";
    SesPublicationNotAvailable => "ACC_SES_PUBLICATION_NOT_AVAILABLE", Gone,
        "The data publication is not available for a session.";
    SesModelIncompatible => "ACC_SES_MODEL_INCOMPATIBLE", Conflict,
        "The active model is not compatible with the requested data publication.";
    SesPublicationWithdrawn => "ACC_SES_PUBLICATION_WITHDRAWN", Gone,
        "The data publication was withdrawn. Renew the session or open a new one.";
    SesPinnedStateGone => "ACC_SES_PINNED_STATE_GONE", Gone,
        "What the session pinned is no longer available. Open a new session.";
    CchPurgeInvalid => "ACC_CCH_PURGE_INVALID", InvalidRequest,
        "The cache purge request is invalid.";
    CchPurgeUnavailable => "ACC_CCH_PURGE_UNAVAILABLE", Unavailable,
        "The cache cannot be purged right now. Try again later.";
    DisNotFound => "ACC_DIS_NOT_FOUND", NotFound,
        "The element does not exist.";
    DisCursorInvalid => "ACC_DIS_CURSOR_INVALID", InvalidRequest,
        "The cursor is not valid. Start again from the first page.";
    DisRequestInvalid => "ACC_DIS_REQUEST_INVALID", InvalidRequest,
        "The discover request is invalid.";
    DisSearchTooLong => "ACC_DIS_SEARCH_TOO_LONG", InvalidRequest,
        "The search text is too long.";
}

impl ErrorCode {
    /// The code whose text is `text`, or `None` for any other text, an exact identity code
    /// included.
    #[must_use]
    pub fn from_text(text: &str) -> Option<Self> {
        Self::ALL.iter().copied().find(|code| code.text() == text)
    }

    /// Whether the class of the code requires `retry_after_seconds` (ERR-2.4).
    #[must_use]
    pub const fn requires_retry_after(self) -> bool {
        matches!(
            self.class(),
            ErrorClass::RateLimited | ErrorClass::Unavailable
        )
    }
}

/// Declares a type of exact causes, written only to the audit log, from its documentation, the
/// only code its client receives and one line per code: variant and text. A cause has no
/// message.
macro_rules! audit_causes {
    ($(#[$doc:meta])* $name:ident => $client:ident { $($variant:ident => $text:literal;)* }) => {
        $(#[$doc])*
        #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
        pub enum $name {
            $(
                #[doc = concat!("`", $text, "`.")]
                $variant,
            )*
        }

        impl $name {
            /// Every cause, in the order of the registry or of its checks.
            pub const ALL: &'static [Self] = &[$(Self::$variant),*];

            /// The text of the code, as the registry writes it.
            #[must_use]
            pub const fn text(self) -> &'static str {
                match self {
                    $(Self::$variant => $text,)*
                }
            }

            #[doc = concat!("The only code the client receives: [`ErrorCode::", stringify!($client), "`].")]
            #[must_use]
            pub const fn client_code(self) -> ErrorCode {
                ErrorCode::$client
            }
        }
    };
}

audit_causes! {
    /// An exact identity code (IDN-11.4): written only to the audit log, never to a client.
    ///
    /// It has no conversion to [`ErrorCode`] other than [`IdentityCause::client_code`], so it
    /// cannot reach a client error document.
    IdentityCause => IdnTokenInvalid {
    AlgorithmNotAllowed => "ACC_IDN_ALGORITHM_NOT_ALLOWED";
    AudienceMismatch => "ACC_IDN_AUDIENCE_MISMATCH";
    IntrospectionUnavailable => "ACC_IDN_INTROSPECTION_UNAVAILABLE";
    IssuerUnknown => "ACC_IDN_ISSUER_UNKNOWN";
    KeysUnavailable => "ACC_IDN_KEYS_UNAVAILABLE";
    KeyUnknown => "ACC_IDN_KEY_UNKNOWN";
    MachineNotAllowed => "ACC_IDN_MACHINE_NOT_ALLOWED";
    SenderProofInvalid => "ACC_IDN_SENDER_PROOF_INVALID";
    SignatureInvalid => "ACC_IDN_SIGNATURE_INVALID";
    SubjectInvalid => "ACC_IDN_SUBJECT_INVALID";
    TokenExpired => "ACC_IDN_TOKEN_EXPIRED";
    TokenInactive => "ACC_IDN_TOKEN_INACTIVE";
    TokenLifetimeTooLong => "ACC_IDN_TOKEN_LIFETIME_TOO_LONG";
    TokenLocation => "ACC_IDN_TOKEN_LOCATION";
    TokenMalformed => "ACC_IDN_TOKEN_MALFORMED";
    TokenNotYetValid => "ACC_IDN_TOKEN_NOT_YET_VALID";
    TokenTooLarge => "ACC_IDN_TOKEN_TOO_LARGE";
    TokenType => "ACC_IDN_TOKEN_TYPE";
    }
}

impl IdentityCause {
    /// The class of every exact identity code: its table gives 401 (ERR-3.5).
    #[must_use]
    pub const fn class(self) -> ErrorClass {
        ErrorClass::Unauthenticated
    }
}

audit_causes! {
    /// The exact cause of an invalid session ticket (SES-2.6), one per check of SES-2.4 except
    /// expiry, in their order: written only to the audit log, as the code of the end record.
    ///
    /// It has no conversion to [`ErrorCode`] other than [`TicketCause::client_code`], so it
    /// cannot reach a client error document.
    TicketCause => SesTicketInvalid {
    TooLarge => "ACC_SES_TICKET_TOO_LARGE";
    Malformed => "ACC_SES_TICKET_MALFORMED";
    Type => "ACC_SES_TICKET_TYPE";
    Algorithm => "ACC_SES_TICKET_ALGORITHM";
    KeyUnknown => "ACC_SES_TICKET_KEY_UNKNOWN";
    Signature => "ACC_SES_TICKET_SIGNATURE";
    Issuer => "ACC_SES_TICKET_ISSUER";
    Environment => "ACC_SES_TICKET_ENVIRONMENT";
    Owner => "ACC_SES_TICKET_OWNER";
    Closed => "ACC_SES_TICKET_CLOSED";
    }
}

/// Declares [`StartupCode`] from one line per code: variant, text and fixed message.
macro_rules! startup_codes {
    ($($variant:ident => $text:literal, $message:literal;)*) => {
        /// A code that stops Accipiter from starting (class "Does not start" of the registry).
        ///
        /// It never reaches a client, so it has no class of ERR-3 and no error document: it is
        /// only an event, with the fixed message of the ERR-1.10 table (ERR-1.5).
        #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
        pub enum StartupCode {
            $(
                #[doc = concat!("`", $text, "`: ", $message)]
                $variant,
            )*
        }

        impl StartupCode {
            /// Every code, in the order of the ERR-1.10 table.
            pub const ALL: &'static [Self] = &[$(Self::$variant),*];

            /// The text of the code, as the registry writes it.
            #[must_use]
            pub const fn text(self) -> &'static str {
                match self {
                    $(Self::$variant => $text,)*
                }
            }

            /// The fixed English message of the code (ERR-1.5, ERR-1.10).
            #[must_use]
            pub const fn message(self) -> &'static str {
                match self {
                    $(Self::$variant => $message,)*
                }
            }
        }
    };
}

startup_codes! {
    OpsSecretInvalid => "ACC_OPS_SECRET_INVALID",
        "A secret does not have the form its use requires.";
    OpsSecretsPermissions => "ACC_OPS_SECRETS_PERMISSIONS",
        "The secrets store has unsafe permissions.";
    OpsSealsNotSeparate => "ACC_OPS_SEALS_NOT_SEPARATE",
        "The seals place must be separate from the durable store.";
    OpsConditionalWriteUnsupported => "ACC_OPS_CONDITIONAL_WRITE_UNSUPPORTED",
        "The durable store does not support conditional writes.";
    OpsLocalPlaceShared => "ACC_OPS_LOCAL_PLACE_SHARED",
        "A local storage directory is already used by another replica.";
    OpsKeyReused => "ACC_OPS_KEY_REUSED",
        "Two uses of keys share the same key.";
    LimMemoryBudget => "ACC_LIM_MEMORY_BUDGET",
        "The declared memory exceeds the budget.";
    ExdEngineVersion => "ACC_EXD_ENGINE_VERSION",
        "The version of the data store engine is not supported.";
    DisValueSearchFieldInvalid => "ACC_DIS_VALUE_SEARCH_FIELD_INVALID",
        "A field listed for the search by value cannot be searched.";
    IdnTrustBundleInvalid => "ACC_IDN_TRUST_BUNDLE_INVALID",
        "The file of trusted authorities is not valid.";
}
