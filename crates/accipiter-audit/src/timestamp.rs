//! The time stamps of the seals from outside (AUD-7.5, AUD-7.7, AUD-7.8).
//!
//! `[[audit.timestamps]]` declares up to two RFC 3161 services ([`TimestampAuthority`]): a
//! [`ServiceName`], the certificate that signs its time stamps, pinned
//! ([`PinnedCertificate`]), and the [`TimestampExchange`] that carries a request to it and its
//! response back. After a seal is stored, the [`crate::SealFollower`] asks each service for a
//! time stamp of every seal of the last 24 hours that lacks one, checks each response
//! ([`Refusal`]) and stores it beside the seal as `seals/<seal number>.<service name>.tsr`
//! (module `follow`). Verification checks every stored time stamp the same way, without the
//! clock condition and the nonce, which only the exchange knows (AUD-7.8, AUD-8.3a).

mod certificate;
mod check;
mod format;
mod request;

use std::fmt;
use std::sync::Arc;

use accipiter_ports::PortFuture;

pub use certificate::{CertificateRejected, PinnedCertificate};
pub use check::Refusal;
pub(crate) use check::{Expected, check};
pub(crate) use request::request;

/// The longest name of a time-stamp service.
const NAME_MAX_LENGTH: usize = 64;

/// The name of a time-stamp service: 1 to 64 characters among `a`-`z`, `0`-`9`, `_` and `-`,
/// so that it is one segment of the name of a time stamp (AUD-7.5).
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct ServiceName(String);

impl ServiceName {
    /// The name `text`, or `None` when it is not one.
    #[must_use]
    pub fn new(text: &str) -> Option<Self> {
        let valid = (1..=NAME_MAX_LENGTH).contains(&text.len())
            && text.bytes().all(|byte| {
                byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'_' || byte == b'-'
            });
        valid.then(|| Self(text.to_owned()))
    }

    /// The name as text.
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for ServiceName {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(&self.0)
    }
}

/// A service as verification knows it: its name and its pinned certificate (AUD-7.7).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DeclaredService {
    /// The name of the service.
    pub name: ServiceName,
    /// The certificate that signs its time stamps.
    pub certificate: PinnedCertificate,
}

/// The exchange did not give a response: the service could not be reached, did not answer in
/// time, or did not answer `200` with a time-stamp reply.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ExchangeFailed;

/// What carries a request to one time-stamp service and its response back (RFC 3161,
/// section 3.4): the program sends it over HTTPS, the tests answer it themselves.
pub trait TimestampExchange: Send + Sync {
    /// Sends the DER bytes of `request` and answers the DER bytes of the response.
    ///
    /// # Errors
    ///
    /// [`ExchangeFailed`] when no response came.
    fn exchange<'a>(&'a self, request: &'a [u8])
    -> PortFuture<'a, Result<Vec<u8>, ExchangeFailed>>;
}

/// One service of `[[audit.timestamps]]`: what it is and how it is reached.
#[derive(Clone)]
pub struct TimestampAuthority {
    /// The name and the certificate.
    pub declared: DeclaredService,
    /// The exchange with the service.
    pub exchange: Arc<dyn TimestampExchange>,
}

impl fmt::Debug for TimestampAuthority {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("TimestampAuthority")
            .field("name", &self.declared.name)
            .finish_non_exhaustive()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn aud_7_5_a_service_name_is_one_segment_of_a_key() {
        for name in ["tsa-a", "tsa_b", "a", &"x".repeat(64)] {
            assert!(ServiceName::new(name).is_some(), "{name}");
        }
        for name in ["", "TSA", "tsa.a", "tsa/a", "tsa a", &"x".repeat(65)] {
            assert!(ServiceName::new(name).is_none(), "{name}");
        }
    }
}
