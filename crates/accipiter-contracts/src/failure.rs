//! Building the `accipiter.error` document of an Accipiter error (ERR-2.1, ERR-1.9).
//!
//! The document is built only from an [`ErrorCode`]: an exact identity code
//! ([`crate::codes::IdentityCause`]) never reaches it. `source` is `accipiter` and `message` is
//! the fixed message of the code (ERR-1.5).

use std::fmt;

use crate::codes::ErrorCode;
use crate::documents::error::{Diagnostic, ErrorContract, ErrorDocument, ErrorSource};
use crate::request_id::RequestId;
use crate::text::NonEmptyText;
use crate::version::ContractVersion;

/// The `contract_version` of the documents built here.
const CONTRACT_VERSION: &str = "1.0.0";

/// An Accipiter error, before it becomes its document.
///
/// `location`, `retry_after_seconds` and `diagnostics` appear in the document only when given.
#[derive(Debug, Clone, PartialEq)]
pub struct AccipiterError {
    code: ErrorCode,
    request_id: RequestId,
    location: Option<String>,
    retry_after_seconds: Option<u64>,
    diagnostics: Option<Vec<Diagnostic>>,
}

impl AccipiterError {
    /// An error with `code` for the request `request_id`.
    #[must_use]
    pub const fn new(code: ErrorCode, request_id: RequestId) -> Self {
        Self {
            code,
            request_id,
            location: None,
            retry_after_seconds: None,
            diagnostics: None,
        }
    }

    /// Sets `location`, a JSON Pointer into the request (ERR-2.2).
    #[must_use]
    pub fn with_location(mut self, location: String) -> Self {
        self.location = Some(location);
        self
    }

    /// Sets `retry_after_seconds`.
    #[must_use]
    pub const fn with_retry_after_seconds(mut self, seconds: u64) -> Self {
        self.retry_after_seconds = Some(seconds);
        self
    }

    /// Sets `diagnostics` (ERR-2.3).
    #[must_use]
    pub fn with_diagnostics(mut self, diagnostics: Vec<Diagnostic>) -> Self {
        self.diagnostics = Some(diagnostics);
        self
    }

    /// The `accipiter.error` document of the error.
    ///
    /// # Errors
    ///
    /// [`RetryAfterRequired`] when the class of the code requires `retry_after_seconds` and none
    /// was given (ERR-2.4).
    pub fn document(self) -> Result<ErrorDocument, RetryAfterRequired> {
        if self.code.requires_retry_after() && self.retry_after_seconds.is_none() {
            return Err(RetryAfterRequired::new(self.code));
        }
        Ok(ErrorDocument {
            contract: ErrorContract,
            contract_version: ContractVersion::fixed(CONTRACT_VERSION),
            code: NonEmptyText::fixed(self.code.text()),
            class: self.code.class(),
            source: ErrorSource::Accipiter,
            message: NonEmptyText::fixed(self.code.message()),
            request_id: self.request_id.into(),
            location: self.location,
            retry_after_seconds: self.retry_after_seconds,
            diagnostics: self.diagnostics,
            additional: serde_json::Map::new(),
        })
    }
}

/// The document of an unexpected failure: `ACC_INTERNAL`, with `request_id` and without detail
/// (ERR-1.9).
///
/// The failure is not read: its detail belongs only to the technical log (ERR-1.6).
#[must_use]
pub fn unexpected_failure<F: ?Sized>(_failure: &F, request_id: RequestId) -> ErrorDocument {
    ErrorDocument {
        contract: ErrorContract,
        contract_version: ContractVersion::fixed(CONTRACT_VERSION),
        code: NonEmptyText::fixed(ErrorCode::Internal.text()),
        class: ErrorCode::Internal.class(),
        source: ErrorSource::Accipiter,
        message: NonEmptyText::fixed(ErrorCode::Internal.message()),
        request_id: request_id.into(),
        location: None,
        retry_after_seconds: None,
        diagnostics: None,
        additional: serde_json::Map::new(),
    }
}

/// An error whose class requires `retry_after_seconds` was built without it (ERR-2.4).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RetryAfterRequired {
    code: ErrorCode,
}

impl RetryAfterRequired {
    /// The failure for `code`.
    #[must_use]
    pub const fn new(code: ErrorCode) -> Self {
        Self { code }
    }

    /// The code that was built without `retry_after_seconds`.
    #[must_use]
    pub const fn code(&self) -> ErrorCode {
        self.code
    }
}

impl fmt::Display for RetryAfterRequired {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            formatter,
            "{} requires retry_after_seconds",
            self.code.text()
        )
    }
}

impl std::error::Error for RetryAfterRequired {}
