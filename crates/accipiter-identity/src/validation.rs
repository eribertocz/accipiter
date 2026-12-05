//! The validation of an access token (IDN-3), in its order, and the resulting identity.

mod building;
mod claims;
pub(crate) mod compact;
pub(crate) mod numeric_date;
pub(crate) mod signature;

use accipiter_ports::{
    AccessToken, IdentityRejection, ProofContext, TokenValidator, UtcTimestamp, ValidatedIdentity,
};
use serde_json::Value;

use crate::algorithm::Algorithm;
use crate::configuration::{IdentitySettings, IssuerSettings};
use crate::introspection::{Introspection, NoIntrospection};
use crate::keys::KeySource;
use crate::sender::{self, ReplayList};

/// Validates access tokens against the trusted issuers, with the keys of a [`KeySource`], and
/// checks with an [`Introspection`] that a token is still active (IDN-9).
///
/// It keeps the `jti` of the `DPoP` proofs it accepted, in memory, for the clock tolerance of
/// their issuer (IDN-10.5).
#[derive(Debug)]
pub struct JwtValidator<S, I = NoIntrospection> {
    settings: IdentitySettings,
    keys: S,
    replays: ReplayList,
    introspection: I,
}

impl<S: KeySource> JwtValidator<S> {
    /// Creates a validator for the issuers of `settings` and the keys of `keys`, without
    /// introspection: see [`JwtValidator::with_introspection`].
    #[must_use]
    pub const fn new(settings: IdentitySettings, keys: S) -> Self {
        Self {
            settings,
            keys,
            replays: ReplayList::new(),
            introspection: NoIntrospection,
        }
    }
}

impl<S: KeySource, I: Introspection> JwtValidator<S, I> {
    /// The same validator, which asks `introspection` about every token of an issuer that
    /// declares `introspection`, after the checks of IDN-3 and before the identity is built
    /// (IDN-9.5).
    #[must_use]
    pub fn with_introspection<J: Introspection>(self, introspection: J) -> JwtValidator<S, J> {
        JwtValidator {
            settings: self.settings,
            keys: self.keys,
            replays: self.replays,
            introspection,
        }
    }

    /// The source of the keys.
    #[must_use]
    pub const fn key_source(&self) -> &S {
        &self.keys
    }

    /// The issuer, chosen by `iss` alone, still untrusted (IDN-3.3). An `iss` that is not a
    /// string is malformed (IDN-3.2).
    fn issuer(
        &self,
        claims: &serde_json::Map<String, Value>,
    ) -> Result<&IssuerSettings, IdentityRejection> {
        claims::text_member(claims, "iss")?
            .and_then(|address| self.settings.issuer_for(address))
            .ok_or(IdentityRejection::IssuerUnknown)
    }
}

/// The algorithm of the header, if the issuer allows it (IDN-3.4).
fn algorithm(issuer: &IssuerSettings, name: &str) -> Result<Algorithm, IdentityRejection> {
    Algorithm::from_name(name)
        .ok()
        .filter(|algorithm| issuer.algorithms.contains(algorithm))
        .ok_or(IdentityRejection::AlgorithmNotAllowed)
}

impl<S: KeySource, I: Introspection> TokenValidator for JwtValidator<S, I> {
    fn validate(
        &self,
        token: &AccessToken,
        proof: Option<&ProofContext>,
        now: UtcTimestamp,
    ) -> Result<ValidatedIdentity, IdentityRejection> {
        let parsed = compact::parse(token.expose())?;
        let issuer = self.issuer(&parsed.claims)?;
        sender::check_scheme(issuer, proof)?;
        let algorithm = algorithm(issuer, &parsed.algorithm)?;
        let keys = self
            .keys
            .keys(&issuer.id)
            .map_err(|_| IdentityRejection::KeysUnavailable)?;
        let key_id = claims::text_member(&parsed.header, "kid")?;
        let keys = match key_id {
            Some(key_id) if keys.find(key_id).is_none() => self
                .keys
                .keys_after_unknown_key(&issuer.id)
                .map_err(|_| IdentityRejection::KeysUnavailable)?,
            _ => keys,
        };
        let key = key_id
            .and_then(|key_id| keys.find(key_id))
            .ok_or(IdentityRejection::KeyUnknown)?;
        signature::verify(algorithm, key, parsed.signing_input, &parsed.signature)?;
        claims::check_audience(&parsed.claims, issuer.audience())?;
        let expires_at = claims::check_validity(&parsed.claims, issuer, now)?;
        let subject = claims::check_subject(&parsed.claims)?;
        claims::check_type(&parsed.header, issuer)?;
        let bound = sender::BoundRequest {
            token: token.expose(),
            claims: &parsed.claims,
            proof,
            now,
        };
        sender::check(issuer, &bound, &self.replays)?;
        self.introspection
            .check(issuer, token.expose(), expires_at, now)?;
        building::identity(issuer, &parsed.claims, subject, expires_at)
    }
}
