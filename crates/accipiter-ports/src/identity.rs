//! The identity interface: from an access token to the identity of the caller (IDN-5).
//!
//! Only the identity component reads the token; every other component receives the
//! [`Identity`] (IDN-5.3).

mod access_token;
mod development;
mod event;
mod names;
mod proof_context;
mod rejection;
mod resulting;
mod scope;
mod sink;

pub use access_token::AccessToken;
pub use development::{
    DevelopmentIssueFailed, DevelopmentRequestInvalid, DevelopmentToken, DevelopmentTokenIssuer,
    DevelopmentTokenRequest, REGISTERED_CLAIMS,
};
pub use event::{DroppedScope, SecurityEvent};
pub use names::{IssuerId, Lane, NameError, Subject};
pub use proof_context::{ProofContext, TokenScheme};
pub use rejection::{IdentityRejection, ScopeInsufficient};
pub use resulting::{Identity, UserType, ValidatedIdentity};
pub use scope::Scope;
pub use sink::{EventSink, IdentityRecord};

use crate::{PortFuture, UtcTimestamp};

/// Validates access tokens.
///
/// The identity is valid only for the request in which it was validated (IDN-5.2), so the
/// caller validates the token of every request.
pub trait TokenValidator: Send + Sync {
    /// Validates `token` at the instant `now` of the request (IDN-3.12).
    ///
    /// `proof` is what the request presents for a sender-constrained token (IDN-10.3). It is
    /// `None` at a door that does not support `DPoP`, where a DPoP-bound token is rejected
    /// (IDN-10.4).
    ///
    /// # Errors
    ///
    /// [`IdentityRejection`] with the exact code of the first check that failed (IDN-3). Any
    /// internal failure is a rejection, never an identity (IDN-1.3).
    fn validate(
        &self,
        token: &AccessToken,
        proof: Option<&ProofContext>,
        now: UtcTimestamp,
    ) -> Result<ValidatedIdentity, IdentityRejection>;

    /// [`TokenValidator::validate`], for a caller that serves other requests at the same time:
    /// an exchange with an issuer is awaited, and the wait holds no thread, so it delays only
    /// the requests that need that exchange (IDN-4.6).
    ///
    /// By default it runs [`TokenValidator::validate`], which suits a validator that never
    /// waits for an issuer.
    ///
    /// # Errors
    ///
    /// As [`TokenValidator::validate`].
    fn validate_awaiting<'a>(
        &'a self,
        token: &'a AccessToken,
        proof: Option<&'a ProofContext>,
        now: UtcTimestamp,
    ) -> PortFuture<'a, Result<ValidatedIdentity, IdentityRejection>> {
        Box::pin(std::future::ready(self.validate(token, proof, now)))
    }
}
