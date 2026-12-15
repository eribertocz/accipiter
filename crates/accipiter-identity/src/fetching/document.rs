//! One request to an issuer under the limits of IDN-4.4, measured with the injected clock.

use accipiter_ports::{Clock, MonotonicInstant};

use super::{
    DevelopmentMode, FetchLimits, HttpsResponse, HttpsTransport, TransportFailure,
    off_the_async_threads,
};

/// The only status code whose body is read.
const OK: u16 = 200;

/// A document an issuer returned.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct FetchedDocument {
    pub(crate) cache_control: Option<String>,
    pub(crate) body: Vec<u8>,
}

/// Why a document of an issuer could not be obtained. Every variant makes the keys unavailable
/// (`ACC_IDN_KEYS_UNAVAILABLE`, IDN-4.2) unless stored keys are still within their maximum.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum FetchFailure {
    /// The address does not use HTTPS outside development mode (IDN-2.4).
    InsecureAddress,
    /// The transport obtained no response.
    Transport(TransportFailure),
    /// The answer took longer than the time limit (IDN-4.4).
    TooSlow,
    /// The body is larger than the size limit (IDN-4.4).
    TooLarge,
    /// The issuer answered with a redirect, which is never followed (IDN-4.4).
    Redirect,
    /// The issuer answered with another status than 200.
    Status,
    /// The document is not the JSON document expected.
    Malformed,
}

/// Requests `address` with the limits of IDN-4.4.
///
/// The limits are checked here as well as in the transport, so that they hold whatever the
/// transport does; the time is measured with the injected clock (ENG-4.2). The exchange is
/// waited for off the asynchronous threads (IDN-4.6).
pub(crate) fn fetch_document<T: HttpsTransport, C: Clock>(
    transport: &T,
    clock: &C,
    mode: DevelopmentMode,
    address: &str,
) -> Result<FetchedDocument, FetchFailure> {
    if !mode.permits(address) {
        return Err(FetchFailure::InsecureAddress);
    }
    let limits = FetchLimits::ISSUER;
    let start = clock.now_monotonic();
    let response = off_the_async_threads(|| transport.get(address, limits))
        .map_err(FetchFailure::Transport)?;
    let (cache_control, body) = checked(clock, start, limits, response)?.into_parts();
    Ok(FetchedDocument {
        cache_control,
        body,
    })
}

/// The response of an exchange that began at `start`, if it kept within `limits` and its status
/// is 200: no redirect is followed (IDN-4.4).
pub(crate) fn checked<C: Clock>(
    clock: &C,
    start: MonotonicInstant,
    limits: FetchLimits,
    response: HttpsResponse,
) -> Result<HttpsResponse, FetchFailure> {
    if clock.now_monotonic().duration_since(start) > limits.total_time {
        return Err(FetchFailure::TooSlow);
    }
    if (300..400).contains(&response.status()) {
        return Err(FetchFailure::Redirect);
    }
    if response.status() != OK {
        return Err(FetchFailure::Status);
    }
    if response.body().len() > limits.maximum_body_bytes {
        return Err(FetchFailure::TooLarge);
    }
    Ok(response)
}
