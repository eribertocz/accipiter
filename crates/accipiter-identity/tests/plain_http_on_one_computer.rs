//! The attack catalog of the identity component again, with an installation and an issuer that use
//! plain HTTP on one computer (API-2.2a, IDN-2.4c): the same tests, with other addresses.
//!
//! `common` gives the addresses `http://localhost:8443` and `http://localhost:8445` to this binary
//! and to no other.

#![cfg(test)]
#![allow(
    clippy::duplicate_mod,
    reason = "the files of the catalog run once more, each with its own shared helpers"
)]

mod common;

#[path = "introspection.rs"]
mod introspection;
#[path = "issuer_exchanges.rs"]
mod issuer_exchanges;
#[path = "issuer_keys.rs"]
mod issuer_keys;
#[path = "moving_an_issuer.rs"]
mod moving_an_issuer;
#[path = "resulting_identity.rs"]
mod resulting_identity;
#[path = "scopes_in_both_claims.rs"]
mod scopes_in_both_claims;
#[path = "sender_constraint.rs"]
mod sender_constraint;
#[path = "validation_order.rs"]
mod validation_order;

use std::sync::{Arc, Mutex};

use accipiter_identity::{
    ConfigurationError, Environment, FetchLimits, FetchedKeySource, FormPost, HttpsResponse,
    HttpsTransport, JwtValidator, TransportFailure,
};
use accipiter_ports::{AccessToken, IdentityRejection, TestClock, TokenValidator};
use common::*;
use serde_json::json;

/// An issuer whose discovery document names `keys` as its `jwks_uri`, and which answers every
/// other address with valid keys. It records the addresses requested.
struct NamesKeysAt {
    keys: &'static str,
    requested: Arc<Mutex<Vec<String>>>,
}

impl HttpsTransport for NamesKeysAt {
    fn get(&self, address: &str, _: FetchLimits) -> Result<HttpsResponse, TransportFailure> {
        self.requested.lock().unwrap().push(address.to_owned());
        let document = if address.contains("/.well-known/") {
            json!({"issuer": COMPANY, "jwks_uri": self.keys})
        } else {
            json!({"keys": [company_signer().jwk("ed-1")]})
        };
        let body = serde_json::to_vec(&document).unwrap();
        Ok(HttpsResponse::new(200, None, body))
    }

    fn post_form(
        &self,
        _: &str,
        _: &FormPost,
        _: FetchLimits,
    ) -> Result<HttpsResponse, TransportFailure> {
        Err(TransportFailure::Connection)
    }
}

/// What a valid token receives when the discovery document names `keys`, and the addresses
/// requested.
fn validated_with_keys_at(keys: &'static str) -> (Result<(), IdentityRejection>, Vec<String>) {
    let requested = Arc::default();
    let transport = NamesKeysAt {
        keys,
        requested: Arc::clone(&requested),
    };
    let clock = TestClock::new(at(NOW));
    let source = FetchedKeySource::new(&settings(), transport, clock, TRANSPORT);
    let token = AccessToken::new(company_token(&claims()));
    let outcome = JwtValidator::new(settings(), source).validate(&token, None, at(NOW));
    let requested = requested.lock().unwrap().clone();
    (outcome.map(drop), requested)
}

#[test]
fn idn_2_6_an_external_issuer_with_the_administration_scope_is_refused_on_one_computer() {
    let external = "max_scopes = [\"accipiter:discover\", \"accipiter:query\"]\nexpected";
    let text = CONFIGURATION.replacen(external, "max_scopes = [\"accipiter:admin\"]\nexpected", 1);
    let problems = checked(raw(&text), Environment::Production).unwrap_err();
    let keys: Vec<&str> = problems.iter().map(ConfigurationError::key).collect();
    assert_eq!(keys, ["identity.issuers[1].max_scopes"]);
}

// Covers: behavior/identity/attack-catalog.md#47
#[test]
fn idn_2_4c_keys_that_discovery_places_on_another_computer_are_not_fetched() {
    let discovery = "http://localhost:8445/realms/internal/.well-known/openid-configuration";
    let local = "http://localhost:8445/keys";
    assert_eq!(
        validated_with_keys_at(local),
        (Ok(()), vec![discovery.to_owned(), local.to_owned()])
    );
    let (outcome, requested) = validated_with_keys_at("http://192.0.2.1/keys");
    assert_eq!(outcome, Err(IdentityRejection::KeysUnavailable));
    assert!(
        requested
            .iter()
            .all(|address| address.contains("/.well-known/")),
        "{requested:?}"
    );
}
