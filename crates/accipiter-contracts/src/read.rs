//! Reading a contract document, with the rejections of CON-1.4.

use std::fmt;

use serde::Serialize;
use serde::de::DeserializeOwned;
use serde_json::Value;

use crate::version;

/// A contract owned by Accipiter (CON-1.2).
pub trait Contract: Serialize + DeserializeOwned {
    /// The value of the `contract` field, the `const` of the schema.
    const NAME: &'static str;
    /// The version of the schema this type follows, the last part of its `$id`.
    const VERSION: &'static str;
    /// The major version of [`Contract::VERSION`]: the only one this type reads.
    const MAJOR_VERSION: u64;

    /// Checks the rules of the schema that the field types cannot hold on their own (`if` and
    /// `then`). Field types hold every other rule.
    ///
    /// # Errors
    ///
    /// Fails when the document breaks one of those rules.
    fn check_conditions(&self) -> Result<(), ReadError> {
        Ok(())
    }
}

/// Why a document does not read as a contract.
///
/// No variant carries any text of the document, which may hold secrets or result values
/// (ENG-3.10). The error code a door returns for each variant is not defined here.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReadError {
    /// The `contract` field names another contract than the one expected (CON-1.4).
    UnknownContract {
        /// The contract expected.
        expected: &'static str,
    },
    /// The `contract_version` has another major version than the one supported (CON-1.4).
    UnsupportedVersion {
        /// The contract read.
        contract: &'static str,
        /// The major version this type reads.
        supported_major: u64,
    },
    /// The document is not JSON, or does not follow the schema of its contract.
    Invalid {
        /// The contract expected.
        contract: &'static str,
    },
}

impl fmt::Display for ReadError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::UnknownContract { expected } => {
                write!(formatter, "the document is not a {expected} document")
            }
            Self::UnsupportedVersion {
                contract,
                supported_major,
            } => write!(
                formatter,
                "the {contract} document is not of major version {supported_major}"
            ),
            Self::Invalid { contract } => {
                write!(
                    formatter,
                    "the document does not follow the {contract} schema"
                )
            }
        }
    }
}

impl std::error::Error for ReadError {}

/// Reads a document of contract `T` from JSON text.
///
/// # Errors
///
/// As [`read_value`]; text that is not JSON is [`ReadError::Invalid`].
pub fn read_str<T: Contract>(text: &str) -> Result<T, ReadError> {
    let value: Value = serde_json::from_str(text).map_err(|_| invalid::<T>())?;
    read_value(&value)
}

/// Reads a document of contract `T`.
///
/// It checks, in this order: the `contract` field names `T`; the `contract_version` has the
/// major version of `T`; the document follows the schema of `T`.
///
/// # Errors
///
/// - [`ReadError::UnknownContract`] when `contract` is a string other than [`Contract::NAME`];
/// - [`ReadError::UnsupportedVersion`] when `contract_version` has the form
///   `<digits>.<digits>.<digits>` with another major version;
/// - [`ReadError::Invalid`] for every other way the document breaks the schema, a missing or
///   malformed `contract` or `contract_version` included.
pub fn read_value<T: Contract>(document: &Value) -> Result<T, ReadError> {
    match document.get("contract").and_then(Value::as_str) {
        Some(name) if name == T::NAME => {}
        Some(_) => return Err(ReadError::UnknownContract { expected: T::NAME }),
        None => return Err(invalid::<T>()),
    }
    let version = document.get("contract_version").and_then(Value::as_str);
    match version.and_then(version::parts) {
        Some((major, _, _)) if major == T::MAJOR_VERSION.to_string() => {}
        Some(_) => {
            return Err(ReadError::UnsupportedVersion {
                contract: T::NAME,
                supported_major: T::MAJOR_VERSION,
            });
        }
        None => return Err(invalid::<T>()),
    }
    let contract = T::deserialize(document).map_err(|_| invalid::<T>())?;
    contract.check_conditions()?;
    Ok(contract)
}

/// The [`ReadError::Invalid`] of contract `T`.
pub(crate) fn invalid<T: Contract>() -> ReadError {
    ReadError::Invalid { contract: T::NAME }
}
