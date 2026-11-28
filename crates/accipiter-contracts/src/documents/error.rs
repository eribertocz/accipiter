//! `accipiter.error`: the document of every error (`spec/contracts/error.md`).

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

use crate::presence::present;
use crate::read::{Contract, ReadError, invalid};
use crate::text::{NonEmptyText, Uuid};
use crate::version::{ContractVersion, contract_name};

contract_name!(ErrorContract, "accipiter.error");

/// An `accipiter.error` document. The schema allows additional properties: they are kept in
/// [`ErrorDocument::additional`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ErrorDocument {
    /// `contract`.
    pub contract: ErrorContract,
    /// `contract_version`.
    pub contract_version: ContractVersion<1>,
    /// `code`.
    pub code: NonEmptyText,
    /// `class`.
    pub class: ErrorClass,
    /// `source`.
    pub source: ErrorSource,
    /// `message`.
    pub message: NonEmptyText,
    /// `request_id`.
    pub request_id: Uuid,
    /// `location`.
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    pub location: Option<String>,
    /// `retry_after_seconds`: required when `class` is `rate_limited` or `unavailable`.
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    pub retry_after_seconds: Option<u64>,
    /// `diagnostics`.
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    pub diagnostics: Option<Vec<Diagnostic>>,
    /// Properties the schema does not name.
    #[serde(flatten)]
    pub additional: Map<String, Value>,
}

/// The class of an error (ERR-2).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ErrorClass {
    /// `invalid_request`.
    InvalidRequest,
    /// `unauthenticated`.
    Unauthenticated,
    /// `forbidden`.
    Forbidden,
    /// `not_found`.
    NotFound,
    /// `conflict`.
    Conflict,
    /// `gone`.
    Gone,
    /// `too_large`.
    TooLarge,
    /// `invalid_query`.
    InvalidQuery,
    /// `result_limit`.
    ResultLimit,
    /// `rate_limited`.
    RateLimited,
    /// `cancelled`.
    Cancelled,
    /// `timeout`.
    Timeout,
    /// `unavailable`.
    Unavailable,
    /// `not_implemented`.
    NotImplemented,
    /// `internal`.
    Internal,
}

/// Who produced the error: `accipiter` or `menura`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ErrorSource {
    /// `accipiter`.
    Accipiter,
    /// `menura`.
    Menura,
}

/// One diagnostic of an error.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Diagnostic {
    /// `code`.
    pub code: NonEmptyText,
    /// `message`.
    pub message: NonEmptyText,
    /// `location`.
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    pub location: Option<String>,
    /// Properties the schema does not name.
    #[serde(flatten)]
    pub additional: Map<String, Value>,
}

impl Contract for ErrorDocument {
    const NAME: &'static str = ErrorContract::TEXT;
    const VERSION: &'static str = "1.0.0";
    const MAJOR_VERSION: u64 = 1;

    /// The `if` and `then` of the schema: `retry_after_seconds` is required when `class` is
    /// `rate_limited` or `unavailable`.
    fn check_conditions(&self) -> Result<(), ReadError> {
        let requires_retry = matches!(
            self.class,
            ErrorClass::RateLimited | ErrorClass::Unavailable
        );
        if requires_retry && self.retry_after_seconds.is_none() {
            return Err(invalid::<Self>());
        }
        Ok(())
    }
}
