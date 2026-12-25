//! Types and schemas of the `accipiter.*` contracts (CON-1.2).
//!
//! - [`documents`]: one type per contract, read with [`read_value`] or [`read_str`], which reject
//!   an unknown `contract` and an unsupported `contract_version` (CON-1.4).
//! - [`base64`]: base64 and base64url, RFC 4648, the one codec of the workspace (ENG-4.1).
//! - [`calendar`]: the proleptic Gregorian calendar and RFC 3339 date-times, the one calendar of
//!   the workspace (ENG-4.1).
//! - [`canonical`]: canonical JSON, RFC 8785 (TEC-4).
//! - [`codes`]: the error codes, their classes and fixed messages (ERR-1); [`failure`] builds
//!   the error document of a code (ERR-2.1).
//! - [`discover`]: the bodies and the answers of the discover functions (DIS-3).
//! - [`stage_one`]: stage 1 of the request path, the check of the request document (REC-2.3).
//! - [`telemetry`]: the targets of the restricted technical log and of the metric observations
//!   (ERR-1.6, OPS-5.2).
//!
//! A contract document is compared and hashed in its canonical form (RFC 8785, TEC-4), and every
//! error code has its class and fixed message (ERR-1):
//!
//! ```
//! use accipiter_contracts::canonical::canonical_json;
//! use accipiter_contracts::codes::ErrorCode;
//!
//! let document = serde_json::json!({ "b": 1, "a": [true, null] });
//! assert_eq!(canonical_json(&document).unwrap(), r#"{"a":[true,null],"b":1}"#);
//! assert_eq!(ErrorCode::RecRequestTooLarge.text(), "ACC_REC_REQUEST_TOO_LARGE");
//! ```

#![forbid(unsafe_code)]

pub mod base64;
pub mod cache_purge;
pub mod calendar;
pub mod canonical;
pub mod codes;
pub mod common;
pub mod discover;
pub mod documents;
pub mod failure;
mod presence;
mod read;
mod request_id;
pub mod stage_one;
pub mod telemetry;
mod text;
mod timestamp;
mod version;

pub use presence::{Nullable, UniqueItems};
pub use read::{Contract, ReadError, read_str, read_value};
pub use request_id::RequestId;
pub use text::{
    CatalogVersion, IdempotencyKey, NonEmptyText, ResultFingerprint, SessionTicket,
    Sha256Reference, Signature, SignedReceipt, SignedSessionSummary, TimeStampToken, Timestamp,
    Uuid, ValueError,
};
pub use version::ContractVersion;
