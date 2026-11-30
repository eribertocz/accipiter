//! A `DPoP` proof: a JWS signed with the key it embeds (RFC 9449, section 4.2).

use std::collections::BTreeSet;

use serde_json::{Map, Value};

use super::thumbprint;
use crate::algorithm::Algorithm;
use crate::keys::KeyMaterial;
use crate::validation::compact;
use crate::validation::numeric_date::Exact;
use crate::validation::signature::verify_material;

/// The `typ` of a `DPoP` proof (RFC 9449, section 4.2).
const PROOF_TYPE: &str = "dpop+jwt";

/// The members of a JWK that only a private key has (RFC 7518, sections 6.2.2, 6.3.2 and 6.4;
/// RFC 8037, section 2). A proof whose `jwk` has one is invalid (RFC 9449, section 4.3).
const PRIVATE_MEMBERS: [&str; 8] = ["d", "p", "q", "dp", "dq", "qi", "oth", "k"];

/// A proof whose signature verified with its own key, and its claims.
pub(super) struct VerifiedProof {
    /// The RFC 7638 thumbprint of the embedded key.
    pub(super) thumbprint: String,
    /// `htm`.
    pub(super) method: String,
    /// `htu`.
    pub(super) uri: String,
    /// `ath`.
    pub(super) token_hash: String,
    /// `iat`.
    pub(super) issued_at: Exact,
    /// `jti`.
    pub(super) id: String,
}

/// Parses and verifies a proof: one JWS in compact serialization with `typ = dpop+jwt`, an
/// algorithm of `algorithms`, an embedded public `jwk` that verifies the signature, and the
/// claims `htm`, `htu`, `ath`, `iat` and `jti`. `None` when any of these fails.
pub(super) fn verify(text: &str, algorithms: &BTreeSet<Algorithm>) -> Option<VerifiedProof> {
    let parsed = compact::parse(text).ok()?;
    let typ = parsed.header.get("typ")?.as_str()?;
    if !typ.eq_ignore_ascii_case(PROOF_TYPE) {
        return None;
    }
    let algorithm = Algorithm::from_name(&parsed.algorithm)
        .ok()
        .filter(|algorithm| algorithms.contains(algorithm))?;
    let jwk = parsed.header.get("jwk")?.as_object()?;
    if PRIVATE_MEMBERS
        .iter()
        .any(|member| jwk.contains_key(*member))
    {
        return None;
    }
    let material = KeyMaterial::from_members(jwk)?;
    verify_material(
        algorithm,
        &material,
        parsed.signing_input,
        &parsed.signature,
    )
    .ok()?;
    let claims = &parsed.claims;
    let issued_at = match claims.get("iat")? {
        Value::Number(number) => Exact::from_number(number)?,
        _ => return None,
    };
    Some(VerifiedProof {
        thumbprint: thumbprint::of(jwk)?,
        method: text_claim(claims, "htm")?,
        uri: text_claim(claims, "htu")?,
        token_hash: text_claim(claims, "ath")?,
        issued_at,
        id: text_claim(claims, "jti")?,
    })
}

fn text_claim(claims: &Map<String, Value>, name: &str) -> Option<String> {
    claims.get(name)?.as_str().map(str::to_owned)
}
