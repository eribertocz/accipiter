//! The documents of what a function finds wrong in its input.

use accipiter_contracts::documents::error::ErrorDocument;
use accipiter_contracts::failure::{AccipiterError, unexpected_failure};
use accipiter_contracts::stage_one::Rejection;
use accipiter_core::RequestId;

/// The document of `rejection` of the request `request_id`, with its additional members.
#[must_use]
pub fn rejection_document(rejection: &Rejection, request_id: RequestId) -> Box<ErrorDocument> {
    let mut document = error_document(rejection.error(request_id), request_id);
    document.additional.extend(rejection.additional());
    document
}

/// The document of `error` of the request `request_id`.
#[must_use]
pub fn error_document(error: AccipiterError, request_id: RequestId) -> Box<ErrorDocument> {
    let document = error.document();
    Box::new(document.unwrap_or_else(|failure| unexpected_failure(&failure, request_id)))
}
