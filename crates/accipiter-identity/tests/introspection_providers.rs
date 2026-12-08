//! Token introspection against the real Keycloak and Ory Hydra (IDN-9, TST-3.2): an active
//! token is accepted, a revoked token is inactive, and an endpoint that cannot be reached gives
//! no answer.
//!
//! The tests need both providers running on loopback, so they are ignored by `cargo test` and
//! run by `just identity-providers`, which the `identity-providers` job of CI calls. Each test
//! revokes only a token it obtained for itself.

#![cfg(test)]

mod providers;

use std::collections::BTreeMap;

use accipiter_identity::ClientSecret;
use accipiter_ports::{AccessToken, IdentityRejection, IssuerId, TokenValidator};
use providers::hydra::{self, HydraClient};
use providers::{Harness, IntrospectingValidator, Providers, issued_at, issuer, keycloak};

/// An endpoint on loopback where nothing listens.
const UNREACHABLE: &str = "http://127.0.0.1:9/introspect";

/// The `[identity.issuers.introspection]` table of an issuer.
fn introspection(client_id: &str, endpoint: &str) -> String {
    format!(
        "[identity.issuers.introspection]\nclient_id = \"{client_id}\"\nendpoint = \"{endpoint}\"\n\
         client_secret = \"secret:introspection\"\n"
    )
}

fn secrets(id: &str, secret: &str) -> BTreeMap<IssuerId, ClientSecret> {
    BTreeMap::from([(
        IssuerId::new(id.to_owned()).unwrap(),
        ClientSecret::new(secret.to_owned()),
    )])
}

fn keycloak_validator(endpoint: &str) -> IntrospectingValidator {
    let table = issuer(
        "keycloak",
        &Providers::get().keycloak_issuer,
        "internal",
        &introspection(keycloak::INTROSPECTION, endpoint),
    );
    let secret = keycloak::introspection_secret();
    Harness::introspecting(&[table], &secrets("keycloak", &secret))
}

/// A Hydra validator for the test `label`, with an introspection client of its own, and a
/// client-credentials client whose tokens it accepts as machines (IDN-8.3). Each test creates
/// its own clients, so that no test deletes a client of another.
fn hydra_validator(label: &str, endpoint: &str) -> (HydraClient, IntrospectingValidator) {
    let introspecting = HydraClient::create(&format!("accipiter-test-introspection-{label}"), &[]);
    let tokens = HydraClient::create(
        &format!("accipiter-test-introspected-{label}"),
        &[providers::RESOURCE],
    );
    let table = issuer(
        "hydra",
        &Providers::get().hydra_issuer,
        "machine",
        &format!(
            "machine_clients = [\"{}\"]\n{}",
            tokens.client_id,
            introspection(&introspecting.client_id, endpoint)
        ),
    );
    let validator = Harness::introspecting(&[table], &secrets("hydra", introspecting.secret()));
    (tokens, validator)
}

fn validate(
    validator: &IntrospectingValidator,
    token: &str,
) -> Result<accipiter_ports::ValidatedIdentity, IdentityRejection> {
    validator.validate(
        &AccessToken::new(token.to_owned()),
        None,
        issued_at(token, 1),
    )
}

#[test]
#[ignore = "needs Keycloak and Hydra on loopback: run `just identity-providers`"]
fn idn_9_1_an_active_keycloak_token_is_accepted_and_a_revoked_one_is_inactive() {
    let validator = keycloak_validator(&keycloak::introspection_endpoint());
    let token = keycloak::fresh_user_token();
    assert!(validate(&validator, &token).is_ok());
    keycloak::revoke(&token);
    assert_eq!(
        validate(&validator, &token),
        Err(IdentityRejection::TokenInactive)
    );
}

#[test]
#[ignore = "needs Keycloak and Hydra on loopback: run `just identity-providers`"]
fn idn_9_1_an_active_hydra_token_is_accepted_and_a_revoked_one_is_inactive() {
    let (client, validator) = hydra_validator("revoked", hydra::INTROSPECTION_ENDPOINT);
    let token = client.resource_token();
    assert!(validate(&validator, &token).is_ok());
    client.revoke(&token);
    assert_eq!(
        validate(&validator, &token),
        Err(IdentityRejection::TokenInactive)
    );
}

#[test]
#[ignore = "needs Keycloak and Hydra on loopback: run `just identity-providers`"]
fn idn_9_3_an_endpoint_that_cannot_be_reached_gives_no_answer() {
    let keycloak = keycloak_validator(UNREACHABLE);
    assert_eq!(
        validate(&keycloak, &keycloak::fresh_user_token()),
        Err(IdentityRejection::IntrospectionUnavailable)
    );
    let (client, hydra) = hydra_validator("unreachable", UNREACHABLE);
    assert_eq!(
        validate(&hydra, &client.resource_token()),
        Err(IdentityRejection::IntrospectionUnavailable)
    );
}

/// How many times each side of the race test writes to Hydra.
const RACE_ROUNDS: usize = 25;

/// The race of #187: one test creates clients while another issues and revokes tokens. Before
/// every write to Hydra took one lock, a creation overlapping a revocation failed with a
/// conflict (status 400). Each side panics on a failed write, so the test fails if any overlap.
#[test]
#[ignore = "needs Keycloak and Hydra on loopback: run `just identity-providers`"]
fn idn_9_3_client_creation_and_token_revocation_in_parallel_never_conflict() {
    let revoking = HydraClient::create("accipiter-test-race-revoking", &[providers::RESOURCE]);
    std::thread::scope(|scope| {
        scope.spawn(|| {
            for _ in 0..RACE_ROUNDS {
                HydraClient::create("accipiter-test-race-created", &[providers::RESOURCE]);
            }
        });
        scope.spawn(|| {
            for _ in 0..RACE_ROUNDS {
                revoking.revoke(&revoking.resource_token());
            }
        });
    });
}
