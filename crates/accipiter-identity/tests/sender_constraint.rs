//! Sender-constrained tokens: `DPoP` proofs (IDN-10), with invented keys and tokens.

#![cfg(test)]

mod common;

use accipiter_contracts::base64;
use accipiter_identity::{JwtValidator, StaticKeySource};
use accipiter_ports::{
    AccessToken, IdentityRejection, ProofContext, TokenScheme, TokenValidator, ValidatedIdentity,
};
use aws_lc_rs::digest::{SHA256, digest};
use common::{
    CONFIGURATION, NOW, Signer, address, at, claims_with, company_token, ed25519, es256, keys,
    settings_of, validator,
};
use serde_json::{Value, json};

const URI: &str = address(
    "https://accipiter.test.example/v1/query",
    "http://localhost:8443/v1/query",
);

/// The company issuer requires `DPoP`.
fn dpop_validator() -> JwtValidator<StaticKeySource> {
    let text = CONFIGURATION.replacen(
        "id = \"company\"\n",
        "id = \"company\"\nsender_constraint = \"dpop\"\n",
        1,
    );
    JwtValidator::new(settings_of(&text), keys())
}

fn client() -> Signer {
    ed25519(7)
}

/// The public JWK of `signer`, without `kid`, as a proof embeds it.
fn embedded(signer: &Signer) -> Value {
    let mut jwk = signer.jwk("unused");
    jwk.as_object_mut().unwrap().remove("kid");
    jwk
}

/// The RFC 7638 thumbprint of an OKP or EC key, computed here independently.
fn thumbprint(jwk: &Value) -> String {
    let canonical = match jwk["kty"].as_str().unwrap() {
        "OKP" => format!(
            r#"{{"crv":"{}","kty":"OKP","x":"{}"}}"#,
            jwk["crv"], jwk["x"]
        ),
        _ => format!(
            r#"{{"crv":"{}","kty":"EC","x":"{}","y":"{}"}}"#,
            jwk["crv"], jwk["x"], jwk["y"]
        ),
    }
    .replace("\"\"", "\"");
    base64::encode_url(digest(&SHA256, canonical.as_bytes()).as_ref())
}

/// A token of the company issuer bound to the key of `client()`.
fn bound_token() -> String {
    company_token(&claims_with(
        &json!({"cnf": {"jkt": thumbprint(&embedded(&client()))}}),
    ))
}

fn token_hash(token: &str) -> String {
    base64::encode_url(digest(&SHA256, token.as_bytes()).as_ref())
}

fn proof_header() -> Value {
    json!({"typ": "dpop+jwt", "alg": "EdDSA", "jwk": embedded(&client())})
}

fn proof_claims(token: &str) -> Value {
    json!({"jti": "proof-1", "htm": "POST", "htu": URI, "iat": NOW, "ath": token_hash(token)})
}

/// Merges `changes` into `value`; a `null` removes the member.
fn changed(mut value: Value, changes: &Value) -> Value {
    for (name, change) in changes.as_object().unwrap() {
        if change.is_null() {
            value.as_object_mut().unwrap().remove(name);
        } else {
            value[name] = change.clone();
        }
    }
    value
}

/// A proof for `token`, signed by `client()`, with header and claim changes.
fn proof(token: &str, header: &Value, claims: &Value) -> String {
    let header = changed(proof_header(), header);
    common::token(&client(), &header, &changed(proof_claims(token), claims))
}

fn context(scheme: TokenScheme, proofs: Vec<String>) -> ProofContext {
    ProofContext::new(scheme, proofs, "POST".to_owned(), URI.to_owned())
}

fn present(
    validator: &JwtValidator<StaticKeySource>,
    token: &str,
    proof: Option<&ProofContext>,
    seconds: i64,
) -> Result<ValidatedIdentity, IdentityRejection> {
    validator.validate(&AccessToken::new(token.to_owned()), proof, at(seconds))
}

/// Presents `token` with one proof of the given changes at the API door, at `NOW`.
fn with_proof(
    token: &str,
    header: &Value,
    claims: &Value,
) -> Result<ValidatedIdentity, IdentityRejection> {
    let proofs = vec![proof(token, header, claims)];
    present(
        &dpop_validator(),
        token,
        Some(&context(TokenScheme::Dpop, proofs)),
        NOW,
    )
}

const INVALID: Result<(), IdentityRejection> = Err(IdentityRejection::SenderProofInvalid);

fn outcome(result: Result<ValidatedIdentity, IdentityRejection>) -> Result<(), IdentityRejection> {
    result.map(|_| ())
}

#[test]
fn idn_10_3_a_valid_proof_is_accepted() {
    let token = bound_token();
    let identity = with_proof(&token, &json!({}), &json!({})).unwrap().identity;
    assert_eq!(identity.subject.as_str(), "alice");
}

#[test]
fn idn_10_1_a_token_without_cnf_is_rejected() {
    let token = company_token(&claims_with(&json!({})));
    assert_eq!(outcome(with_proof(&token, &json!({}), &json!({}))), INVALID);
    let no_thumbprint = company_token(&claims_with(&json!({"cnf": {"x5t#S256": "AA"}})));
    assert_eq!(
        outcome(with_proof(&no_thumbprint, &json!({}), &json!({}))),
        INVALID
    );
}

#[test]
fn idn_10_1_a_missing_proof_is_rejected() {
    let token = bound_token();
    let without = context(TokenScheme::Dpop, Vec::new());
    assert_eq!(
        outcome(present(&dpop_validator(), &token, Some(&without), NOW)),
        INVALID
    );
}

#[test]
fn idn_10_1_a_proof_signed_by_another_key_is_rejected() {
    let token = bound_token();
    let header = proof_header();
    let forged = common::token(&ed25519(8), &header, &proof_claims(&token));
    let proofs = context(TokenScheme::Dpop, vec![forged]);
    assert_eq!(
        outcome(present(&dpop_validator(), &token, Some(&proofs), NOW)),
        INVALID
    );
}

#[test]
fn idn_10_3_the_scheme_must_be_dpop() {
    let token = bound_token();
    let proofs = vec![proof(&token, &json!({}), &json!({}))];
    let bearer = context(TokenScheme::Bearer, proofs);
    assert_eq!(
        outcome(present(&dpop_validator(), &token, Some(&bearer), NOW)),
        INVALID
    );
}

#[test]
fn idn_10_3_exactly_one_proof() {
    let token = bound_token();
    let one = proof(&token, &json!({}), &json!({}));
    let two = proof(&token, &json!({}), &json!({"jti": "proof-2"}));
    let both = context(TokenScheme::Dpop, vec![one, two]);
    assert_eq!(
        outcome(present(&dpop_validator(), &token, Some(&both), NOW)),
        INVALID
    );
    let not_a_jws = context(TokenScheme::Dpop, vec!["not-a-proof".to_owned()]);
    assert_eq!(
        outcome(present(&dpop_validator(), &token, Some(&not_a_jws), NOW)),
        INVALID
    );
}

#[test]
fn idn_10_3_the_type_is_dpop_jwt() {
    let token = bound_token();
    for typ in [json!("at+jwt"), json!("JWT"), json!(null), json!(1)] {
        let result = with_proof(&token, &json!({"typ": typ}), &json!({}));
        assert_eq!(outcome(result), INVALID, "{typ}");
    }
    let upper = with_proof(&token, &json!({"typ": "DPoP+JWT"}), &json!({}));
    assert_eq!(outcome(upper), Ok(()));
}

#[test]
fn idn_10_3_the_algorithm_is_an_allowed_asymmetric_one() {
    let token = bound_token();
    for alg in ["none", "HS256", "ES384", "RS256"] {
        let result = with_proof(&token, &json!({"alg": alg}), &json!({}));
        assert_eq!(outcome(result), INVALID, "{alg}");
    }
    let mut header = proof_header();
    header["alg"] = json!("ES256");
    header["jwk"] = embedded(es256());
    let bound = company_token(&claims_with(
        &json!({"cnf": {"jkt": thumbprint(&embedded(es256()))}}),
    ));
    let es = common::token(es256(), &header, &proof_claims(&bound));
    let proofs = context(TokenScheme::Dpop, vec![es]);
    assert_eq!(
        outcome(present(&dpop_validator(), &bound, Some(&proofs), NOW)),
        Ok(())
    );
}

#[test]
fn idn_10_3_the_algorithm_must_be_in_the_list_of_the_issuer() {
    let text = CONFIGURATION.replacen(
        "id = \"company\"\n",
        "id = \"company\"\nsender_constraint = \"dpop\"\nalgorithms = [\"EdDSA\"]\n",
        1,
    );
    let validator = JwtValidator::new(settings_of(&text), keys());
    let mut header = proof_header();
    header["alg"] = json!("ES256");
    header["jwk"] = embedded(es256());
    let bound = company_token(&claims_with(
        &json!({"cnf": {"jkt": thumbprint(&embedded(es256()))}}),
    ));
    let es = common::token(es256(), &header, &proof_claims(&bound));
    let proofs = context(TokenScheme::Dpop, vec![es]);
    assert_eq!(
        outcome(present(&validator, &bound, Some(&proofs), NOW)),
        INVALID
    );
}

#[test]
fn idn_10_3_the_proof_embeds_a_public_jwk() {
    let token = bound_token();
    let missing = with_proof(&token, &json!({"jwk": null}), &json!({}));
    assert_eq!(outcome(missing), INVALID);
    let mut private = embedded(&client());
    private["d"] = json!(base64::encode_url(&[7; 32]));
    let with_private = with_proof(&token, &json!({"jwk": private}), &json!({}));
    assert_eq!(outcome(with_private), INVALID);
    let symmetric = with_proof(
        &token,
        &json!({"jwk": {"kty": "oct", "k": "AA"}}),
        &json!({}),
    );
    assert_eq!(outcome(symmetric), INVALID);
}

#[test]
fn idn_10_3_the_signature_verifies_with_the_embedded_key() {
    let token = bound_token();
    let valid = proof(&token, &json!({}), &json!({}));
    let (input, _) = valid.rsplit_once('.').unwrap();
    let tampered = format!("{input}.{}", base64::encode_url(&[0; 64]));
    let proofs = context(TokenScheme::Dpop, vec![tampered]);
    assert_eq!(
        outcome(present(&dpop_validator(), &token, Some(&proofs), NOW)),
        INVALID
    );
}

#[test]
fn idn_10_3_the_thumbprint_equals_cnf_jkt() {
    let other = company_token(&claims_with(
        &json!({"cnf": {"jkt": thumbprint(&embedded(&ed25519(8)))}}),
    ));
    assert_eq!(outcome(with_proof(&other, &json!({}), &json!({}))), INVALID);
}

#[test]
fn idn_10_3_htm_is_the_method_of_the_request() {
    let token = bound_token();
    for htm in [json!("GET"), json!("post"), json!(null)] {
        let result = with_proof(&token, &json!({}), &json!({"htm": htm}));
        assert_eq!(outcome(result), INVALID, "{htm}");
    }
}

#[test]
fn idn_10_3_htu_is_the_uri_of_the_request_without_query_and_fragment() {
    let token = bound_token();
    for htu in [
        json!(address(
            "https://accipiter.test.example/v1/models",
            "http://localhost:8443/v1/models"
        )),
        json!("https://other.test.example/v1/query"),
        json!(null),
    ] {
        let result = with_proof(&token, &json!({}), &json!({"htu": htu}));
        assert_eq!(outcome(result), INVALID, "{htu}");
    }
    let with_query = with_proof(&token, &json!({}), &json!({"htu": format!("{URI}?a=1#b")}));
    assert_eq!(outcome(with_query), Ok(()));
    let proofs = vec![proof(&token, &json!({}), &json!({}))];
    let request = ProofContext::new(
        TokenScheme::Dpop,
        proofs,
        "POST".to_owned(),
        format!("{URI}?limit=5"),
    );
    assert_eq!(
        outcome(present(&dpop_validator(), &token, Some(&request), NOW)),
        Ok(())
    );
}

#[test]
fn idn_10_3_ath_is_the_hash_of_the_token() {
    let token = bound_token();
    for ath in [
        json!(token_hash("another token")),
        json!(null),
        json!(token),
    ] {
        let result = with_proof(&token, &json!({}), &json!({"ath": ath}));
        assert_eq!(outcome(result), INVALID);
    }
}

#[test]
fn idn_10_3_iat_is_within_the_clock_tolerance() {
    let token = bound_token();
    for iat in [json!(NOW - 61), json!(NOW + 61), json!(null), json!("now")] {
        let result = with_proof(&token, &json!({}), &json!({"iat": iat}));
        assert_eq!(outcome(result), INVALID, "{iat}");
    }
    for iat in [NOW - 60, NOW + 60] {
        let result = with_proof(&token, &json!({}), &json!({"iat": iat}));
        assert_eq!(outcome(result), Ok(()), "{iat}");
    }
}

#[test]
fn idn_10_3_jti_is_required() {
    let token = bound_token();
    let result = with_proof(&token, &json!({}), &json!({"jti": null}));
    assert_eq!(outcome(result), INVALID);
}

#[test]
fn idn_10_5_a_replayed_jti_is_rejected() {
    let validator = dpop_validator();
    let token = bound_token();
    let proofs = context(
        TokenScheme::Dpop,
        vec![proof(&token, &json!({}), &json!({}))],
    );
    assert_eq!(
        outcome(present(&validator, &token, Some(&proofs), NOW)),
        Ok(())
    );
    assert_eq!(
        outcome(present(&validator, &token, Some(&proofs), NOW)),
        INVALID
    );
    let fresh = context(
        TokenScheme::Dpop,
        vec![proof(&token, &json!({}), &json!({"iat": NOW + 30}))],
    );
    assert_eq!(
        outcome(present(&validator, &token, Some(&fresh), NOW + 30)),
        INVALID
    );
}

#[test]
fn idn_10_5_the_same_jti_is_accepted_again_after_the_window() {
    let validator = dpop_validator();
    let token = bound_token();
    let first = context(
        TokenScheme::Dpop,
        vec![proof(&token, &json!({}), &json!({}))],
    );
    assert_eq!(
        outcome(present(&validator, &token, Some(&first), NOW)),
        Ok(())
    );
    let late = NOW + 61;
    let again = context(
        TokenScheme::Dpop,
        vec![proof(&token, &json!({}), &json!({"iat": late}))],
    );
    assert_eq!(
        outcome(present(&validator, &token, Some(&again), late)),
        Ok(())
    );
}

#[test]
fn idn_10_4_a_dpop_bound_token_at_a_door_without_dpop_is_rejected() {
    let token = bound_token();
    assert_eq!(
        outcome(present(&dpop_validator(), &token, None, NOW)),
        INVALID
    );
    assert_eq!(outcome(present(&validator(), &token, None, NOW)), INVALID);
    let unbound = company_token(&claims_with(&json!({})));
    assert_eq!(
        outcome(present(&dpop_validator(), &unbound, None, NOW)),
        INVALID
    );
    assert_eq!(outcome(present(&validator(), &unbound, None, NOW)), Ok(()));
}

#[test]
fn idn_10_2_by_default_no_proof_is_required_and_dpop_is_no_token() {
    let token = company_token(&claims_with(&json!({})));
    let bearer = context(TokenScheme::Bearer, Vec::new());
    assert_eq!(
        outcome(present(&validator(), &token, Some(&bearer), NOW)),
        Ok(())
    );
    let dpop = context(
        TokenScheme::Dpop,
        vec![proof(&token, &json!({}), &json!({}))],
    );
    assert_eq!(
        outcome(present(&validator(), &token, Some(&dpop), NOW)),
        Err(IdentityRejection::TokenMissing)
    );
}

#[test]
fn idn_1_7_a_rejected_proof_never_shows_the_proof_or_the_token() {
    let token = bound_token();
    let forged = common::token(&ed25519(8), &proof_header(), &proof_claims(&token));
    let proofs = context(TokenScheme::Dpop, vec![forged.clone()]);
    let rejection = present(&dpop_validator(), &token, Some(&proofs), NOW).unwrap_err();
    for shown in [
        format!("{rejection:?}"),
        rejection.to_string(),
        format!("{proofs:?}"),
    ] {
        assert!(!shown.contains(forged.get(..20).unwrap()));
        assert!(!shown.contains(token.get(..20).unwrap()));
    }
}
