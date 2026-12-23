//! A request refused before it started: its error, and what its one record needs (AUD-2.2).

use accipiter_contracts::RequestId;
use accipiter_contracts::codes::ErrorCode;
use accipiter_contracts::documents::error::ErrorDocument;
use accipiter_ports::{AuditEvent, ModelVersion, RequestContext, Status};

use super::progress::Progress;
use super::{Received, failures, records};

/// A request refused before it started: its error, the exact code of its end record when it
/// differs from the code of the error (SES-2.6), the warnings of the compiler, and the model it
/// had pinned, if any, which the record of a discover function names (DIS-1.7a).
pub(super) struct Refusal {
    pub(super) document: Box<ErrorDocument>,
    pub(super) exact: Option<&'static str>,
    pub(super) warnings: Vec<String>,
    pub(super) model: Option<ModelVersion>,
}

impl Refusal {
    /// The refusal with the code `code`, whose end record carries `exact`.
    pub(super) fn exactly(code: ErrorCode, exact: &'static str, request_id: RequestId) -> Self {
        Self {
            document: Box::new(failures::code(code, request_id)),
            exact: (exact != code.text()).then_some(exact),
            warnings: Vec::new(),
            model: None,
        }
    }

    /// The end record of the refused request `received`, with `context`.
    pub(super) fn record(&self, received: &Received, context: RequestContext) -> AuditEvent {
        records::rejection(received, context, self.status(), self.warnings.clone())
    }

    /// The status of the end record: the exact code (SES-2.6, REC-11.3).
    pub(super) fn status(&self) -> Status {
        match self.exact {
            Some(exact) => Status::Error {
                code: std::borrow::Cow::Borrowed(exact),
            },
            None => records::error_status(&self.document),
        }
    }
}

impl From<ErrorDocument> for Refusal {
    fn from(document: ErrorDocument) -> Self {
        Box::new(document).into()
    }
}

impl From<Box<ErrorDocument>> for Refusal {
    fn from(document: Box<ErrorDocument>) -> Self {
        Self {
            document,
            exact: None,
            warnings: Vec::new(),
            model: None,
        }
    }
}

/// Where a request that has no answer was refused.
pub(super) enum RefusedAt {
    /// Before the work: by a limit, the check or the pin.
    Before(Refusal),
    /// By the work.
    ByWork(Refusal),
}

impl<R: Into<Refusal>> From<R> for RefusedAt {
    fn from(refusal: R) -> Self {
        Self::Before(refusal.into())
    }
}

/// A request refused before it started, whose refusal is still to be recorded: the context of
/// its record and its status.
pub(super) struct Refused {
    pub(super) refusal: Refusal,
    pub(super) context: RequestContext,
    pub(super) progress: Progress,
}
