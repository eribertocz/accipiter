//! Sender-constrained tokens: the `DPoP` proof of possession of an issuer that requires it
//! (IDN-10, RFC 9449).
//!
//! Only the API door supports `DPoP`: at any other one its [`ProofContext`] tells the scheme of the
//! token and nothing else, and a DPoP-bound token is rejected (IDN-10.4). Every failure of these
//! checks is `ACC_IDN_SENDER_PROOF_INVALID` (IDN-10.1).

mod proof;
mod replay;
mod thumbprint;

pub(crate) use replay::ReplayList;

use accipiter_contracts::common::Door;
use accipiter_ports::{IdentityRejection, ProofContext, TokenScheme, UtcTimestamp};
use aws_lc_rs::digest::{SHA256, digest};
use serde_json::{Map, Value};

use crate::configuration::{IssuerSettings, SenderConstraint};
use crate::validation::numeric_date::Exact;
use accipiter_contracts::base64;

/// The request a token arrived with, as the sender checks read it.
pub(crate) struct BoundRequest<'a> {
    /// The text of the access token.
    pub(crate) token: &'a str,
    /// The claims of the access token, already validated (IDN-3).
    pub(crate) claims: &'a Map<String, Value>,
    /// What the door read for `DPoP`, or `None` at a door without `DPoP` (IDN-10.4).
    pub(crate) proof: Option<&'a ProofContext>,
    /// The instant of the request (IDN-3.12).
    pub(crate) now: UtcTimestamp,
}

/// Whether `door` supports `DPoP` (IDN-10.4).
pub(crate) const fn supported_at(door: Door) -> bool {
    match door {
        Door::Api => true,
        Door::Mcp | Door::Sql => false,
    }
}

/// For an issuer without `DPoP`, the `DPoP` scheme carries no token, like any other scheme that
/// is not `Bearer` (IDN-1.5).
///
/// # Errors
///
/// [`IdentityRejection::TokenMissing`] for the `DPoP` scheme with such an issuer.
pub(crate) fn check_scheme(
    issuer: &IssuerSettings,
    proof: Option<&ProofContext>,
) -> Result<(), IdentityRejection> {
    let dpop_scheme = proof.is_some_and(|proof| proof.scheme() == TokenScheme::Dpop);
    if issuer.sender_constraint == SenderConstraint::None && dpop_scheme {
        return Err(IdentityRejection::TokenMissing);
    }
    Ok(())
}

/// The sender constraint of a token that passed IDN-3 (IDN-10.1, IDN-10.3, IDN-10.4).
///
/// An issuer with `DPoP` requires a valid proof at the API door and is rejected at every other
/// door. A token with `cnf` is rejected at a door without `DPoP`, whatever its issuer.
///
/// # Errors
///
/// [`IdentityRejection::SenderProofInvalid`] for a missing `cnf`, a missing proof or any failed
/// check of the proof.
pub(crate) fn check(
    issuer: &IssuerSettings,
    request: &BoundRequest<'_>,
    replays: &ReplayList,
) -> Result<(), IdentityRejection> {
    let verified = match (issuer.sender_constraint, request.proof) {
        (SenderConstraint::None, Some(_)) => true,
        (SenderConstraint::None, None) => !request.claims.contains_key("cnf"),
        (SenderConstraint::Dpop, None) => false,
        (SenderConstraint::Dpop, Some(context)) => {
            verify(issuer, request, context, replays).is_some()
        }
    };
    if verified {
        Ok(())
    } else {
        Err(IdentityRejection::SenderProofInvalid)
    }
}

/// The checks of RFC 9449, section 4.3, without a nonce; `None` when one fails. The `jti` is
/// recorded last, only for a proof that passed every other check (IDN-10.5).
fn verify(
    issuer: &IssuerSettings,
    request: &BoundRequest<'_>,
    context: &ProofContext,
    replays: &ReplayList,
) -> Option<()> {
    if context.scheme() != TokenScheme::Dpop {
        return None;
    }
    let [proof] = context.expose_proofs() else {
        return None;
    };
    let confirmation = request.claims.get("cnf")?.get("jkt")?.as_str()?;
    let proof = proof::verify(proof, &issuer.algorithms)?;
    let token_hash = base64::encode_url(digest(&SHA256, request.token.as_bytes()).as_ref());
    let bound = proof.thumbprint == confirmation
        && proof.method == context.method()
        && without_query_and_fragment(&proof.uri) == without_query_and_fragment(context.uri())
        && proof.token_hash == token_hash;
    if !bound {
        return None;
    }
    let now = Exact::nanoseconds(request.now.unix_nanoseconds());
    let tolerance = Exact::seconds(issuer.clock_tolerance_seconds);
    let recent =
        proof.issued_at >= now.minus(&tolerance) && proof.issued_at <= now.plus(&tolerance);
    if !recent {
        return None;
    }
    let latest = if proof.issued_at > now {
        &proof.issued_at
    } else {
        &now
    };
    let forget_after = latest.plus(&tolerance).floor_nanoseconds();
    replays
        .first_use(&proof.id, forget_after, request.now.unix_nanoseconds())
        .then_some(())
}

/// The URI without its query and its fragment (RFC 9449, section 4.3).
fn without_query_and_fragment(uri: &str) -> &str {
    uri.split(['?', '#']).next().unwrap_or(uri)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn idn_10_3_query_and_fragment_are_left_out_of_htu() {
        assert_eq!(
            without_query_and_fragment("https://a.example/v1/q?x=1#y"),
            "https://a.example/v1/q"
        );
        assert_eq!(
            without_query_and_fragment("https://a.example/v1/q#y?x"),
            "https://a.example/v1/q"
        );
        assert_eq!(
            without_query_and_fragment("https://a.example/v1"),
            "https://a.example/v1"
        );
    }
}
