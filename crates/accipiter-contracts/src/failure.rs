//! Building the `accipiter.error` document of an error Accipiter raises (ERR-2.1, ERR-1.3,
//! ERR-1.9).
//!
//! The document is built only from an [`ErrorCode`], with `source = "accipiter"`, or from an
//! [`ExecutionCode`] of Accipiter's own executor, with `source = "menura"` (ERR-1.3). An exact
//! identity code ([`crate::codes::IdentityCause`]) never reaches it. `message` is the fixed
//! message of the code (ERR-1.5).
//!
//! `retry_after_seconds` follows ERR-2.4: an error of class `unavailable` carries 30 seconds
//! from the moment it is built, and an error of class `rate_limited` yields no document until its
//! seconds are given ([`RetryAfterRequired`]).

use std::fmt;

use crate::codes::{ErrorCode, ExecutionCode};
use crate::documents::error::{Diagnostic, ErrorClass, ErrorContract, ErrorDocument, ErrorSource};
use crate::request_id::RequestId;
use crate::text::NonEmptyText;
use crate::version::ContractVersion;

/// The `contract_version` of the documents built here.
const CONTRACT_VERSION: &str = "1.0.0";

/// `retry_after_seconds` of an error of class `unavailable` whose rule states no other value
/// (ERR-2.4).
pub const UNAVAILABLE_RETRY_AFTER_SECONDS: u64 = 30;

/// The code of an error, with what its document takes from it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum RaisedCode {
    /// An Accipiter code.
    Accipiter(ErrorCode),
    /// A Menura `REXE` code raised by Accipiter's own executor.
    Execution(ExecutionCode),
}

impl RaisedCode {
    const fn text(self) -> &'static str {
        match self {
            Self::Accipiter(code) => code.text(),
            Self::Execution(code) => code.text(),
        }
    }

    const fn class(self) -> ErrorClass {
        match self {
            Self::Accipiter(code) => code.class(),
            Self::Execution(code) => code.class(),
        }
    }

    const fn message(self) -> &'static str {
        match self {
            Self::Accipiter(code) => code.message(),
            Self::Execution(code) => code.message(),
        }
    }

    const fn source(self) -> ErrorSource {
        match self {
            Self::Accipiter(_) => ErrorSource::Accipiter,
            Self::Execution(_) => ErrorSource::Menura,
        }
    }

    /// The `retry_after_seconds` the code carries before any is given (ERR-2.4).
    const fn default_retry_after_seconds(self) -> Option<u64> {
        match self.class() {
            ErrorClass::Unavailable => Some(UNAVAILABLE_RETRY_AFTER_SECONDS),
            _ => None,
        }
    }
}

/// An error Accipiter raises, before it becomes its document.
///
/// `location`, `retry_after_seconds` and `diagnostics` appear in the document only when given,
/// except the `retry_after_seconds` of the class `unavailable`, 30 by default (ERR-2.4).
#[derive(Debug, Clone, PartialEq)]
pub struct AccipiterError {
    code: RaisedCode,
    request_id: RequestId,
    location: Option<String>,
    retry_after_seconds: Option<u64>,
    diagnostics: Option<Vec<Diagnostic>>,
}

impl AccipiterError {
    /// An error with `code` for the request `request_id`.
    #[must_use]
    pub const fn new(code: ErrorCode, request_id: RequestId) -> Self {
        Self::raised(RaisedCode::Accipiter(code), request_id)
    }

    /// The error of a `REXE` code that Accipiter's own executor raises for the request
    /// `request_id` (ERR-1.3): its document has `source = "menura"`.
    #[must_use]
    pub const fn from_executor(code: ExecutionCode, request_id: RequestId) -> Self {
        Self::raised(RaisedCode::Execution(code), request_id)
    }

    const fn raised(code: RaisedCode, request_id: RequestId) -> Self {
        Self {
            code,
            request_id,
            location: None,
            retry_after_seconds: code.default_retry_after_seconds(),
            diagnostics: None,
        }
    }

    /// Sets `location`, a JSON Pointer into the request (ERR-2.2).
    #[must_use]
    pub fn with_location(mut self, location: String) -> Self {
        self.location = Some(location);
        self
    }

    /// Sets `retry_after_seconds`, replacing the default of the class `unavailable` (ERR-2.4).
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
    /// [`RetryAfterRequired`] when the code is of class `rate_limited` and no
    /// `retry_after_seconds` was given (ERR-2.4).
    pub fn document(self) -> Result<ErrorDocument, RetryAfterRequired> {
        if let (RaisedCode::Accipiter(code), None) = (self.code, self.retry_after_seconds)
            && code.requires_retry_after()
        {
            return Err(RetryAfterRequired::new(code));
        }
        Ok(ErrorDocument {
            contract: ErrorContract,
            contract_version: ContractVersion::fixed(CONTRACT_VERSION),
            code: NonEmptyText::fixed(self.code.text()),
            class: self.code.class(),
            source: self.code.source(),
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
