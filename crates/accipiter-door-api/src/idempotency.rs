//! The header `Idempotency-Key`, which stands for the field `idempotency_key` of a request
//! (API-3.2, REC-10.1).

use accipiter_contracts::IdempotencyKey;
use accipiter_contracts::codes::ErrorCode;
use accipiter_contracts::documents::request::Request;
use accipiter_contracts::failure::AccipiterError;
use accipiter_contracts::stage_one::Rejection;
use accipiter_core::RequestId;
use axum::http::{HeaderMap, HeaderName};

/// The header of API-3.2.
const IDEMPOTENCY_KEY: HeaderName = HeaderName::from_static("idempotency-key");

/// Gives `request`, which answers `request_id` and is at `place` of the body, a JSON Pointer, the
/// key of `headers`.
///
/// # Errors
///
/// A malformed request for a key without the form of REC-10.1 or a repeated header, and
/// `ACC_API_IDEMPOTENCY_MISMATCH` for a key unlike the one of the body.
pub(crate) fn take_key(
    headers: &HeaderMap,
    (place, request): (&str, &mut Request),
    request_id: RequestId,
) -> Result<(), AccipiterError> {
    let mut values = headers.get_all(IDEMPOTENCY_KEY).iter();
    let Some(first) = values.next() else {
        return Ok(());
    };
    let text = first.to_str().ok().filter(|_| values.next().is_none());
    let key = text.and_then(|text| IdempotencyKey::try_from(text.to_owned()).ok());
    let Some(key) = key else {
        // The member of the request that the header stands for.
        let location = format!("{place}/idempotency_key");
        return Err(Rejection::Malformed { location }.error(request_id));
    };
    if request
        .idempotency_key
        .as_ref()
        .is_some_and(|it| *it != key)
    {
        let code = ErrorCode::ApiIdempotencyMismatch;
        return Err(AccipiterError::new(code, request_id));
    }
    request.idempotency_key = Some(key);
    Ok(())
}
