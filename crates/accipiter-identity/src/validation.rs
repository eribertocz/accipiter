//! The validation of an access token (IDN-3), in its order, and the resulting identity.

mod building;
mod claims;
pub(crate) mod compact;
mod explaining;
pub(crate) mod numeric_date;
pub(crate) mod signature;

use accipiter_contracts::common::Door;
use accipiter_ports::{
    AccessToken, IdentityRejection, PortFuture, ProofContext, Subject, TokenValidator,
    UtcTimestamp, ValidatedIdentity,
};
use serde_json::Value;

use crate::algorithm::Algorithm;
use crate::configuration::{IdentitySettings, IssuerSettings};
use crate::introspection::{Introspection, NoIntrospection};
use crate::keys::{KeySet, KeySource};
use crate::sender::{self, ReplayList};

pub use explaining::Explained;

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

/// A token whose checks before the keys passed: the door it is presented at, its parts, its
/// issuer, its algorithm and the `kid` it names.
struct Prepared<'a> {
    door: Door,
    parsed: compact::ParsedToken<'a>,
    issuer: &'a IssuerSettings,
    algorithm: Algorithm,
    key_id: Option<String>,
}

impl<S: KeySource, I: Introspection> JwtValidator<S, I> {
    /// The checks before the keys, in their order (IDN-3.2 to IDN-3.4), and the `kid`.
    fn prepare<'a>(
        &'a self,
        door: Door,
        token: &'a AccessToken,
        proof: Option<&ProofContext>,
    ) -> Result<Prepared<'a>, IdentityRejection> {
        let parsed = compact::parse(token.expose())?;
        let issuer = self.issuer(&parsed.claims)?;
        sender::check_scheme(issuer, proof)?;
        let algorithm = algorithm(issuer, &parsed.algorithm)?;
        let key_id = claims::text_member(&parsed.header, "kid")?.map(str::to_owned);
        Ok(Prepared {
            door,
            parsed,
            issuer,
            algorithm,
            key_id,
        })
    }

    /// The checks from the signature to the sender constraint (IDN-3.5 to IDN-3.11, IDN-10),
    /// with the key set `keys`; the `exp` and the subject of the token.
    fn check_with_keys(
        &self,
        prepared: &Prepared<'_>,
        keys: &KeySet,
        token: &AccessToken,
        proof: Option<&ProofContext>,
        now: UtcTimestamp,
    ) -> Result<(UtcTimestamp, Subject), IdentityRejection> {
        let Prepared {
            door,
            parsed,
            issuer,
            algorithm,
            key_id,
        } = prepared;
        let key = key_id
            .as_deref()
            .and_then(|key_id| keys.find(key_id))
            .ok_or(IdentityRejection::KeyUnknown)?;
        signature::verify(*algorithm, key, parsed.signing_input, &parsed.signature)?;
        let audience = issuer
            .audience_at(*door)
            .ok_or(IdentityRejection::AudienceMismatch)?;
        claims::check_audience(&parsed.claims, audience)?;
        let expires_at = claims::check_validity(&parsed.claims, issuer, now)?;
        let subject = claims::check_subject(&parsed.claims)?;
        claims::check_type(&parsed.header, issuer)?;
        let bound = sender::BoundRequest {
            token: token.expose(),
            claims: &parsed.claims,
            proof: proof.filter(|_| sender::supported_at(*door)),
            now,
        };
        sender::check(issuer, &bound, &self.replays)?;
        Ok((expires_at, subject))
    }

    /// Whether the keys `keys` lack the `kid` of `prepared`, so that IDN-4.3 applies.
    fn lacks_key(prepared: &Prepared<'_>, keys: &KeySet) -> bool {
        prepared
            .key_id
            .as_deref()
            .is_some_and(|key_id| keys.find(key_id).is_none())
    }

    /// Validates `token` at `door`, on the calling thread (IDN-3, MCP-2.4b).
    fn validate_blocking(
        &self,
        door: Door,
        token: &AccessToken,
        proof: Option<&ProofContext>,
        now: UtcTimestamp,
    ) -> Result<ValidatedIdentity, IdentityRejection> {
        let prepared = self.prepare(door, token, proof)?;
        let id = &prepared.issuer.id;
        let unavailable = |_| IdentityRejection::KeysUnavailable;
        let mut keys = self.keys.keys(id).map_err(unavailable)?;
        if Self::lacks_key(&prepared, &keys) {
            keys = self.keys.keys_after_unknown_key(id).map_err(unavailable)?;
        }
        let (expires_at, subject) = self.check_with_keys(&prepared, &keys, token, proof, now)?;
        self.introspection
            .check(prepared.issuer, token.expose(), expires_at, now)?;
        prepared.identity(subject, expires_at)
    }
}

impl Prepared<'_> {
    /// The identity of `subject`, once every check passed.
    fn identity(
        &self,
        subject: Subject,
        expires_at: UtcTimestamp,
    ) -> Result<ValidatedIdentity, IdentityRejection> {
        building::identity(
            self.door,
            self.issuer,
            &self.parsed.claims,
            subject,
            expires_at,
        )
    }
}

impl<S: KeySource, I: Introspection> TokenValidator for JwtValidator<S, I> {
    fn validate(
        &self,
        token: &AccessToken,
        proof: Option<&ProofContext>,
        now: UtcTimestamp,
    ) -> Result<ValidatedIdentity, IdentityRejection> {
        self.validate_blocking(Door::Api, token, proof, now)
    }

    fn validate_awaiting<'a>(
        &'a self,
        token: &'a AccessToken,
        proof: Option<&'a ProofContext>,
        now: UtcTimestamp,
    ) -> PortFuture<'a, Result<ValidatedIdentity, IdentityRejection>> {
        self.validate_at(Door::Api, token, proof, now)
    }

    fn validate_at<'a>(
        &'a self,
        door: Door,
        token: &'a AccessToken,
        proof: Option<&'a ProofContext>,
        now: UtcTimestamp,
    ) -> PortFuture<'a, Result<ValidatedIdentity, IdentityRejection>> {
        Box::pin(async move {
            let prepared = self.prepare(door, token, proof)?;
            let id = &prepared.issuer.id;
            let unavailable = |_| IdentityRejection::KeysUnavailable;
            let mut keys = self.keys.keys_awaiting(id).await.map_err(unavailable)?;
            if Self::lacks_key(&prepared, &keys) {
                keys = self
                    .keys
                    .keys_after_unknown_key_awaiting(id)
                    .await
                    .map_err(unavailable)?;
            }
            let (expires_at, subject) =
                self.check_with_keys(&prepared, &keys, token, proof, now)?;
            self.introspection
                .check_awaiting(prepared.issuer, token.expose(), expires_at, now)
                .await?;
            prepared.identity(subject, expires_at)
        })
    }
}
