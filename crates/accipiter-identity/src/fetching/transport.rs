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
    date: Option<String>,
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
            date: None,
        }
    }

    /// The same response with the value `date` of its `Date` header, which the clock check of
    /// start-up reads (OPS-1.4).
    #[must_use]
    pub fn with_date(mut self, date: String) -> Self {
        self.date = Some(date);
        self
    }

    /// The value of the `Date` header, if any.
    #[must_use]
    pub fn date(&self) -> Option<&str> {
        self.date.as_deref()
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

/// A form posted to an introspection endpoint (IDN-9.5): the value of the `Authorization`
/// header and the `application/x-www-form-urlencoded` body.
///
/// It carries the access token and the client secret, so neither appears in `Debug`
/// (IDN-1.7, ENG-3.10).
#[derive(Clone, PartialEq, Eq)]
pub struct FormPost {
    authorization: String,
    body: Vec<u8>,
}

impl FormPost {
    /// A form with the `Authorization` value `authorization` and the encoded `body`.
    pub(crate) const fn new(authorization: String, body: Vec<u8>) -> Self {
        Self {
            authorization,
            body,
        }
    }

    /// The value of the `Authorization` header.
    #[must_use]
    pub fn authorization(&self) -> &str {
        &self.authorization
    }

    /// The body, encoded as `application/x-www-form-urlencoded`.
    #[must_use]
    pub fn body(&self) -> &[u8] {
        &self.body
    }
}

impl fmt::Debug for FormPost {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.debug_struct("FormPost").finish_non_exhaustive()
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
/// A `GET` request carries no header and no body: no token and no credential (IDN-1.8). The
/// only request that carries the token is the introspection form, sent to the endpoint the
/// issuer declares (IDN-9.5).
pub trait HttpsTransport: Send + Sync {
    /// Sends one `GET` request to `address` and returns its response, within `limits`. A
    /// redirect is returned as it is, never followed (IDN-4.4).
    ///
    /// # Errors
    ///
    /// [`TransportFailure`] when no complete response arrived within `limits`.
    fn get(&self, address: &str, limits: FetchLimits) -> Result<HttpsResponse, TransportFailure>;

    /// Sends one `POST` request to `address` with the `Authorization` header and the
    /// `application/x-www-form-urlencoded` body of `form`, and returns its response, within
    /// `limits`. A redirect is returned as it is, never followed (IDN-4.4, IDN-9.5).
    ///
    /// # Errors
    ///
    /// [`TransportFailure`] when no complete response arrived within `limits`.
    fn post_form(
        &self,
        address: &str,
        form: &FormPost,
        limits: FetchLimits,
    ) -> Result<HttpsResponse, TransportFailure>;
}
