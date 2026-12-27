//! The RFC 9457 form of an error document (ERR-3.1).
//!
//! The body is an `application/problem+json` object: `type` is `urn:accipiter:error:<code>`,
//! `title` the message of the document, `status` the HTTP status that the table of its code gives,
//! if it gives one ([`code_status`]), and otherwise that of its class ([`status_of`], ERR-3
//! table), and every field of `accipiter.error` is an extension member. The body is written in canonical JSON
//! (RFC 8785), so the same document gives the same bytes on every platform (ENG-4.1).
//!
//! This module names no HTTP library: it returns the status, the media type and the body, and the
//! transport sends them.

use accipiter_contracts::canonical::{CanonicalError, canonical_json};
use accipiter_contracts::codes::ErrorCode;
use accipiter_contracts::documents::error::{ErrorClass, ErrorDocument, ErrorSource};
use serde_json::Value;

/// The media type of an error body (RFC 9457).
pub(crate) const PROBLEM_MEDIA_TYPE: &str = "application/problem+json";

/// The prefix of `type`: a stable address per code.
const TYPE_PREFIX: &str = "urn:accipiter:error:";

/// An error document rendered for a response.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Problem {
    /// The HTTP status of the code, or else of its class.
    pub(crate) status: u16,
    /// Always [`PROBLEM_MEDIA_TYPE`].
    pub(crate) media_type: &'static str,
    /// The problem object, in canonical JSON.
    pub(crate) body: Vec<u8>,
}

/// The HTTP status of `class` (ERR-3 table).
pub(crate) const fn status_of(class: ErrorClass) -> u16 {
    match class {
        ErrorClass::InvalidRequest => 400,
        ErrorClass::Unauthenticated => 401,
        ErrorClass::Forbidden => 403,
        ErrorClass::NotFound => 404,
        ErrorClass::Conflict | ErrorClass::Cancelled => 409,
        ErrorClass::Gone => 410,
        ErrorClass::TooLarge => 413,
        ErrorClass::InvalidQuery | ErrorClass::ResultLimit => 422,
        ErrorClass::RateLimited => 429,
        ErrorClass::Internal => 500,
        ErrorClass::NotImplemented => 501,
        ErrorClass::Unavailable => 503,
        ErrorClass::Timeout => 504,
    }
}

/// The HTTP status that the table of `code` gives, if it gives one (ERR-3.1). The codes whose
/// table gives 401, 403 or 429 take the class of that status instead (ERR-3.5), so their status
/// is that of their class.
pub(crate) const fn code_status(code: ErrorCode) -> Option<u16> {
    match code {
        ErrorCode::ApiUnsupportedMediaType => Some(415),
        ErrorCode::ApiMethodNotAllowed => Some(405),
        ErrorCode::ApiNotAcceptable => Some(406),
        _ => None,
    }
}

/// The HTTP status of `document`: that of its Accipiter code, if its table gives one, and
/// otherwise that of its class (ERR-3.1).
fn status_of_document(document: &ErrorDocument) -> u16 {
    let code = match document.source {
        ErrorSource::Accipiter => ErrorCode::from_text(document.code.as_str()),
        ErrorSource::Menura => None,
    };
    code.and_then(code_status)
        .unwrap_or_else(|| status_of(document.class))
}

/// Renders `document` as an `application/problem+json` body (ERR-3.1).
///
/// The members `type`, `title` and `status` replace any additional property of the document with
/// the same name.
///
/// # Errors
///
/// [`CanonicalError`] when the document has no canonical JSON form.
pub(crate) fn problem(document: &ErrorDocument) -> Result<Problem, CanonicalError> {
    let status = status_of_document(document);
    let Ok(Value::Object(mut members)) = serde_json::to_value(document) else {
        return Err(CanonicalError::NotJson);
    };
    members.insert(
        "type".to_owned(),
        Value::String(format!("{TYPE_PREFIX}{}", document.code.as_str())),
    );
    members.insert(
        "title".to_owned(),
        Value::String(document.message.as_str().to_owned()),
    );
    members.insert("status".to_owned(), Value::from(status));
    let body = canonical_json(&Value::Object(members))?.into_bytes();
    Ok(Problem {
        status,
        media_type: PROBLEM_MEDIA_TYPE,
        body,
    })
}

#[cfg(test)]
mod tests;
