//! The interface of the HTTPS client, so that tests use an issuer simulated in memory.

use std::fmt;
use std::time::Duration;

/// The limits of one request to an issuer (IDN-4.4).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FetchLimits {
    /// The longest time the whole exchange may take.
    pub total_time: Duration,
    /// The largest response body, in bytes.
    pub maximum_body_bytes: usize,
}

impl FetchLimits {
    /// The limits of every request to an issuer: 5 seconds and 1 MiB (IDN-4.4).
    pub const ISSUER: Self = Self {
        total_time: Duration::from_secs(5),
        maximum_body_bytes: 1024 * 1024,
    };
}

/// A response of an issuer, as the transport received it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HttpsResponse {
    status: u16,
    cache_control: Option<String>,
    body: Vec<u8>,
}

impl HttpsResponse {
    /// A response with the status code `status`, the value of its `Cache-Control` header, if
    /// any, and its body.
    #[must_use]
    pub const fn new(status: u16, cache_control: Option<String>, body: Vec<u8>) -> Self {
        Self {
            status,
            cache_control,
            body,
        }
    }

    /// The status code.
    #[must_use]
    pub const fn status(&self) -> u16 {
        self.status
    }

    /// The value of the `Cache-Control` header, if any.
    #[must_use]
    pub fn cache_control(&self) -> Option<&str> {
        self.cache_control.as_deref()
    }

    /// The body.
    #[must_use]
    pub fn body(&self) -> &[u8] {
        &self.body
    }

    /// The `Cache-Control` value and the body, taken out of the response.
    pub(crate) fn into_parts(self) -> (Option<String>, Vec<u8>) {
        (self.cache_control, self.body)
    }
}

/// Why the transport obtained no response. No variant carries an address or a body.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TransportFailure {
    /// The exchange took longer than the time limit.
    TimedOut,
    /// The body exceeded the size limit.
    TooLarge,
    /// The address could not be reached, or the exchange failed.
    Connection,
}

impl fmt::Display for TransportFailure {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(match self {
            Self::TimedOut => "the issuer did not answer in time",
            Self::TooLarge => "the response of the issuer is too large",
            Self::Connection => "the issuer could not be reached",
        })
    }
}

impl std::error::Error for TransportFailure {}

/// Sends requests to issuers.
///
/// The interface has no way to send a header or a body: a request carries no token and no
/// credential (IDN-1.8).
pub trait HttpsTransport: Send + Sync {
    /// Sends one `GET` request to `address` and returns its response, within `limits`. A
    /// redirect is returned as it is, never followed (IDN-4.4).
    ///
    /// # Errors
    ///
    /// [`TransportFailure`] when no complete response arrived within `limits`.
    fn get(&self, address: &str, limits: FetchLimits) -> Result<HttpsResponse, TransportFailure>;
}
