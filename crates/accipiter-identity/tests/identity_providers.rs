//! The attack-catalog rows that depend on real tokens and keys, against Keycloak and Ory Hydra
//! (TST-3.2). Every test uses the real `FetchedKeySource` and the real `JwtValidator`.
//!
//! The tests need both providers running on loopback, so they are ignored by `cargo test` and
//! run by `just identity-providers`, which the `identity-providers` job of CI calls.

#![cfg(test)]

mod common;
mod providers;

use std::sync::atomic::Ordering;
use std::time::Duration;

use accipiter_contracts::base64;
use accipiter_ports::{
    DroppedScope, IdentityRejection, ProofContext, Scope, SecurityEvent, TokenScheme, UserType,
};
use aws_lc_rs::digest::{SHA256, digest};
use providers::{Harness, Providers, decoded, issuer, keycloak};
use serde_json::{Value, json};

const URI: &str = "https://accipiter.test.example/v1/query";

fn keycloak_issuer(user_type: &str, extra: &str) -> String {
    issuer(
        "keycloak",
        &Providers::get().keycloak_issuer,
        user_type,
        extra,
    )
}

fn hydra_issuer(user_type: &str, extra: &str) -> String {
    issuer("hydra", &Providers::get().hydra_issuer, user_type, extra)
}

/// Both providers as plain trusted issuers; Hydra's client-credentials tokens are machines.
fn both() -> Harness {
    Harness::new(&[keycloak_issuer("internal", ""), hydra_issuer("machine", "")])
}

/// A valid access token of each provider, for `identity.resource`.
fn valid_tokens() -> [(&'static str, &'static str); 2] {
    let providers = Providers::get();
    [
        ("keycloak", providers.user_access.as_str()),
        ("hydra", providers.hydra.as_str()),
    ]
}

fn rejection(harness: &Harness, token: &str) -> IdentityRejection {
    harness.validate(token).unwrap_err()
}

#[test]
#[ignore = "needs Keycloak and Hydra on loopback: run `just identity-providers`"]
fn idn_3_6_a_signature_altered_by_one_byte_is_rejected() {
    let harness = both();
    for (provider, token) in valid_tokens() {
        assert!(harness.validate(token).is_ok(), "{provider}");
        let (input, signature) = token.rsplit_once('.').unwrap();
        let mut bytes = base64::decode_url(signature).unwrap();
        bytes[10] ^= 0x01;
        let altered = format!("{input}.{}", base64::encode_url(&bytes));
        assert_eq!(
            rejection(&harness, &altered),
            IdentityRejection::SignatureInvalid,
            "{provider}"
        );
    }
}

#[test]
#[ignore = "needs Keycloak and Hydra on loopback: run `just identity-providers`"]
fn idn_3_6_content_altered_with_the_original_signature_is_rejected() {
    let harness = both();
    for (provider, token) in valid_tokens() {
        let (header, mut claims) = decoded(token);
        claims["zone"] = json!("south");
        let signature = token.rsplit('.').next().unwrap();
        let altered = format!(
            "{}.{}.{signature}",
            common::encode_part(&header),
            common::encode_part(&claims)
        );
        assert_eq!(
            rejection(&harness, &altered),
            IdentityRejection::SignatureInvalid,
            "{provider}"
        );
    }
}

#[test]
#[ignore = "needs Keycloak and Hydra on loopback: run `just identity-providers`"]
fn idn_3_3_an_undeclared_issuer_is_rejected() {
    let providers = Providers::get();
    let only_hydra = Harness::new(&[hydra_issuer("machine", "")]);
    let only_keycloak = Harness::new(&[keycloak_issuer("internal", "")]);
    assert_eq!(
        rejection(&only_hydra, &providers.user_access),
        IdentityRejection::IssuerUnknown
    );
    assert_eq!(
        rejection(&only_keycloak, &providers.hydra),
        IdentityRejection::IssuerUnknown
    );
}

/// The address with its trailing slash removed, or one added.
fn slash_variant(address: &str) -> String {
    address
        .strip_suffix('/')
        .map_or_else(|| format!("{address}/"), str::to_owned)
}

#[test]
#[ignore = "needs Keycloak and Hydra on loopback: run `just identity-providers`"]
fn idn_2_3_an_issuer_equal_but_for_a_trailing_slash_or_case_is_rejected() {
    let providers = Providers::get();
    let cases = [
        (
            &providers.keycloak_issuer,
            "internal",
            &providers.user_access,
        ),
        (&providers.hydra_issuer, "machine", &providers.hydra),
    ];
    for (address, user_type, token) in cases {
        for variant in [slash_variant(address), address.to_uppercase()] {
            let harness = Harness::new(&[issuer("variant", &variant, user_type, "")]);
            assert_eq!(
                rejection(&harness, token),
                IdentityRejection::IssuerUnknown,
                "{variant}"
            );
        }
    }
}

#[test]
#[ignore = "needs Keycloak and Hydra on loopback: run `just identity-providers`"]
fn idn_3_7_a_token_issued_for_another_service_is_rejected() {
    let providers = Providers::get();
    let harness = both();
    for token in [&providers.other_audience, &providers.hydra_other_audience] {
        assert_eq!(
            rejection(&harness, token),
            IdentityRejection::AudienceMismatch
        );
    }
}

#[test]
#[ignore = "needs Keycloak and Hydra on loopback: run `just identity-providers`"]
fn idn_3_7_an_identity_token_of_the_same_issuer_is_rejected_by_audience() {
    let harness = both();
    assert_eq!(
        rejection(&harness, &Providers::get().user_identity),
        IdentityRejection::AudienceMismatch
    );
}

#[test]
#[ignore = "needs Keycloak and Hydra on loopback: run `just identity-providers`"]
fn idn_3_10_a_token_without_sub_is_rejected() {
    let token = &Providers::get().without_subject;
    assert!(decoded(token).1.get("sub").is_none());
    assert_eq!(rejection(&both(), token), IdentityRejection::SubjectInvalid);
}

#[test]
#[ignore = "needs Keycloak and Hydra on loopback: run `just identity-providers`"]
fn idn_2_5_the_same_sub_in_two_issuers_gives_two_identities() {
    let providers = Providers::get();
    let keycloak_subject = decoded(&providers.user_access).1["sub"].clone();
    assert_eq!(decoded(&providers.hydra).1["sub"], keycloak_subject);
    let harness = both();
    let first = harness.validate(&providers.user_access).unwrap().identity;
    let second = harness.validate(&providers.hydra).unwrap().identity;
    assert_eq!(first.subject, second.subject);
    assert_eq!(first.issuer_id.as_str(), "keycloak");
    assert_eq!(second.issuer_id.as_str(), "hydra");
}

#[test]
#[ignore = "needs Keycloak and Hydra on loopback: run `just identity-providers`"]
fn idn_6_3_an_external_issuer_scope_above_its_ceiling_is_dropped_with_an_event() {
    let providers = Providers::get();
    let machines = format!(
        "allow_external_machines = true\nmachine_clients = [\"{}\"]",
        providers.hydra_client_id
    );
    let harness = Harness::new(&[
        keycloak_issuer("external", ""),
        hydra_issuer("external", &machines),
    ]);
    let event = SecurityEvent::ScopeAboveCeiling(DroppedScope::Service(Scope::Admin));
    for (provider, token) in valid_tokens() {
        let scopes = decoded(token).1["scope"].as_str().unwrap().to_owned();
        assert!(scopes.split(' ').any(|scope| scope == "accipiter:admin"));
        let validated = harness.validate(token).unwrap();
        assert!(
            validated.identity.scopes.contains(&Scope::Query),
            "{provider}"
        );
        assert!(
            !validated.identity.scopes.contains(&Scope::Admin),
            "{provider}"
        );
        assert!(validated.events.contains(&event), "{provider}");
    }
}

#[test]
#[ignore = "needs Keycloak and Hydra on loopback: run `just identity-providers`"]
fn idn_7_3_a_role_outside_roles_allow_is_dropped() {
    let roles = "roles_claim = \"realm_access.roles\"\nroles_allow = [\"zone_analyst\"]\n\
                 [identity.issuers.attributes]\nzone = \"zone\"";
    let harness = Harness::new(&[keycloak_issuer("internal", roles)]);
    let token = &Providers::get().user_access;
    let granted = &decoded(token).1["realm_access"]["roles"];
    assert!(granted.as_array().unwrap().contains(&json!("intruder")));
    let identity = harness.validate(token).unwrap().identity;
    assert_eq!(
        identity.roles.into_iter().collect::<Vec<_>>(),
        ["zone_analyst"]
    );
    assert_eq!(identity.attributes["zone"], json!("north"));
}

#[test]
#[ignore = "needs Keycloak and Hydra on loopback: run `just identity-providers`"]
fn idn_4_2_stored_keys_are_kept_while_the_issuer_does_not_answer_then_expire() {
    for (provider, token) in valid_tokens() {
        let harness = both();
        assert!(harness.validate(token).is_ok(), "{provider}");
        harness.transport.blocked.store(true, Ordering::SeqCst);
        harness.clock.0.advance(Duration::from_hours(24));
        assert!(harness.validate(token).is_ok(), "{provider}");
        assert!(
            harness.transport.refused.load(Ordering::SeqCst) > 0,
            "{provider}"
        );
        harness.clock.0.advance(Duration::from_secs(31));
        assert_eq!(
            rejection(&harness, token),
            IdentityRejection::KeysUnavailable,
            "{provider}"
        );
    }
}

#[test]
#[ignore = "needs Keycloak and Hydra on loopback: run `just identity-providers`"]
fn idn_8_3_a_hydra_client_credentials_token_needs_machine_clients() {
    let providers = Providers::get();
    let (_, claims) = decoded(&providers.hydra);
    assert_eq!(claims["sub"], claims["client_id"]);
    let without = Harness::new(&[hydra_issuer("internal", "")]);
    assert_eq!(
        rejection(&without, &providers.hydra),
        IdentityRejection::MachineNotAllowed
    );
    let listed = format!("machine_clients = [\"{}\"]", providers.hydra_client_id);
    let with = Harness::new(&[hydra_issuer("internal", &listed)]);
    let identity = with.validate(&providers.hydra).unwrap().identity;
    assert_eq!(identity.user_type, UserType::Machine);
}

#[test]
#[ignore = "needs Keycloak and Hydra on loopback: run `just identity-providers`"]
fn idn_8_3_a_keycloak_service_account_is_marked_by_machine_claim() {
    let providers = Providers::get();
    let username = &decoded(&providers.keycloak_machine).1["preferred_username"];
    assert!(username.as_str().unwrap().starts_with("service-account-"));
    let marker = "machine_claim = \"preferred_username\"\n\
                  machine_claim_prefix = \"service-account-\"";
    let unlisted = Harness::new(&[keycloak_issuer("internal", marker)]);
    assert_eq!(
        rejection(&unlisted, &providers.keycloak_machine),
        IdentityRejection::MachineNotAllowed
    );
    let person = unlisted.validate(&providers.user_access).unwrap().identity;
    assert_eq!(person.user_type, UserType::Internal);
    let listed = format!("{marker}\nmachine_clients = [\"{}\"]", keycloak::MACHINE);
    let listed = Harness::new(&[keycloak_issuer("internal", &listed)]);
    let machine = listed
        .validate(&providers.keycloak_machine)
        .unwrap()
        .identity;
    assert_eq!(machine.user_type, UserType::Machine);
}

fn token_hash(token: &str) -> String {
    base64::encode_url(digest(&SHA256, token.as_bytes()).as_ref())
}

/// A `DPoP` proof of the client key `es256()` for `POST` on `uri`, issued at `issued_at`; `label`
/// keeps its `jti` apart from the other proofs of the run.
fn proof(label: &str, uri: &str, issued_at: i64, token: Option<&str>) -> String {
    let mut jwk = common::es256().jwk("unused");
    jwk.as_object_mut().unwrap().remove("kid");
    let header = json!({"typ": "dpop+jwt", "alg": "ES256", "jwk": jwk});
    let mut claims = json!({"jti": format!("{label}-{issued_at}-{}", token.is_some()),
                            "htm": "POST", "htu": uri, "iat": issued_at});
    if let Some(token) = token {
        claims["ath"] = json!(token_hash(token));
    }
    common::token(common::es256(), &header, &claims)
}

/// A `DPoP`-bound access token of Keycloak, bound to the key `es256()`, obtained with a proof
/// labelled `label`.
fn dpop_token(label: &str) -> String {
    Providers::get();
    let fresh = keycloak::user_tokens(keycloak::PUBLIC, None, None);
    let now = decoded(fresh["access_token"].as_str().unwrap()).1["iat"]
        .as_i64()
        .unwrap();
    let response = keycloak::user_tokens(
        keycloak::DPOP,
        None,
        Some(proof(label, &keycloak::token_endpoint(), now, None)),
    );
    assert_eq!(response["token_type"], "DPoP");
    response["access_token"].as_str().unwrap().to_owned()
}

#[test]
#[ignore = "needs Keycloak and Hydra on loopback: run `just identity-providers`"]
fn idn_10_3_a_dpop_bound_keycloak_token_needs_its_proof() {
    let token = dpop_token("acceptance");
    let issued = decoded(&token).1["iat"].as_i64().unwrap();
    let harness = Harness::new(&[keycloak_issuer("internal", "sender_constraint = \"dpop\"")]);
    let proofs = vec![proof("acceptance", URI, issued + 1, Some(&token))];
    let with_proof =
        ProofContext::new(TokenScheme::Dpop, proofs, "POST".to_owned(), URI.to_owned());
    assert!(harness.validate_with(&token, Some(&with_proof)).is_ok());
    let as_bearer = ProofContext::new(
        TokenScheme::Bearer,
        Vec::new(),
        "POST".to_owned(),
        URI.to_owned(),
    );
    assert_eq!(
        harness.validate_with(&token, Some(&as_bearer)).unwrap_err(),
        IdentityRejection::SenderProofInvalid
    );
}

/// The names of the members of a JSON object, never their values.
fn names(value: &Value) -> Vec<&str> {
    value
        .as_object()
        .unwrap()
        .keys()
        .map(String::as_str)
        .collect()
}

fn observe(what: &str, token: &str) {
    let (header, claims) = decoded(token);
    let marked = claims.get("client_id").is_some() && claims.get("sub") == claims.get("client_id");
    println!(
        "observed {what}: typ={} header={:?} claims={:?} sub_equals_client_id={marked}",
        header["typ"],
        names(&header),
        names(&claims)
    );
}

#[test]
#[ignore = "needs Keycloak and Hydra on loopback: run `just identity-providers`"]
fn tst_3_2_the_shape_of_the_real_tokens_is_reported() {
    let providers = Providers::get();
    observe("keycloak user", &providers.user_access);
    observe("keycloak client credentials", &providers.keycloak_machine);
    observe("keycloak dpop", &dpop_token("observation"));
    observe("hydra client credentials", &providers.hydra);
    let internal = Harness::new(&[keycloak_issuer("internal", "")]);
    let outcome = internal
        .validate(&providers.keycloak_machine)
        .map(|validated| validated.identity.user_type);
    println!("observed keycloak client credentials in an internal issuer: {outcome:?}");
}
