//! Reading the input of the session functions that take a body, and writing the news of a session
//! (SES-3.10, SES-5.2, SES-5.4).

use accipiter_contracts::documents::session::{OpenSessionBody, RenewSessionBody};
use accipiter_contracts::stage_one::{Rejection, RequestSizeLimit};
use accipiter_core::interfaces::{SessionNews, SessionOperation};
use serde_json::{Value, json};

use crate::body::RequestBody;

/// The opening of a session with what `body` carries (SES-3.10).
///
/// # Errors
///
/// The [`Rejection`] of the first check of the body that fails.
pub fn read_opening(body: RequestBody<'_>) -> Result<SessionOperation, Rejection> {
    let read = OpenSessionBody::read(body.whole()?, RequestSizeLimit::DEFAULT)?;
    Ok(SessionOperation::Open(read))
}

/// The renewal of a session with what `body` carries (SES-5.4).
///
/// # Errors
///
/// The [`Rejection`] of the first check of the body that fails.
pub fn read_renewal(body: RequestBody<'_>) -> Result<SessionOperation, Rejection> {
    let read = RenewSessionBody::read(body.whole()?, RequestSizeLimit::DEFAULT)?;
    Ok(SessionOperation::Renew(read))
}

/// The document of `news`, as SES-5.2 writes them.
#[must_use]
pub fn news_value(news: &SessionNews) -> Value {
    json!({
        "session_id": news.session_id.as_str(),
        "changed": news.changed,
        "usable": news.usable,
    })
}
