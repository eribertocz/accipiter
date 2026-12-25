//! Development mode: its configuration, the test issuer and its tokens (IDN-2.4, IDN-2.7,
//! IDN-12.2 to IDN-12.8).

#![cfg(test)]

mod common;

use accipiter_contracts::base64;
use accipiter_identity::{
    ConfigurationProblem, DevelopmentIssuer, Environment, IdentitySettings, InstallationTransport,
    JwtValidator, StaticKeySource,
};
use accipiter_ports::{
    AccessToken, DevelopmentTokenIssuer, DevelopmentTokenRequest, IdentityRejection, Scope,
    SeededRandomness, TokenValidator, UserType, UtcTimestamp,
};
use common::*;
use serde_json::{Value, json};

fn development() -> String {
    CONFIGURATION.replacen("[identity]\n", "[identity]\ndev_issuer = true\n", 1)
}

fn problems(text: &str, environment: Environment) -> Vec<(String, ConfigurationProblem)> {
    IdentitySettings::check(raw(text), environment)
        .unwrap_err()
        .into_iter()
        .map(|error| (error.key().to_owned(), error.problem()))
        .collect()
}

fn at(seconds: i64) -> UtcTimestamp {
    UtcTimestamp::from_unix_nanoseconds(i128::from(seconds) * 1_000_000_000)
}

/// The test issuer of `text`, its validator, and a token of `body` issued at [`NOW`].
fn issued(body: &str, seed: u64) -> (JwtValidator<impl accipiter_identity::KeySource>, String) {
    let settings = IdentitySettings::check(raw(&development()), Environment::Test).unwrap();
    let issuer = DevelopmentIssuer::generate(&settings, &SeededRandomness::new(seed))
        .unwrap()
        .unwrap();
    let request = DevelopmentTokenRequest::from_json(body.as_bytes()).unwrap();
    let token = issuer
        .issue(&request, at(NOW), &SeededRandomness::new(9))
        .unwrap();
    let keys = issuer.key_source(StaticKeySource::new());
    (
        JwtValidator::new(settings, keys),
        token.access_token.expose().to_owned(),
    )
}

fn part(token: &str, index: usize) -> Value {
    let text = token.split('.').nth(index).unwrap();
    serde_json::from_slice(&base64::decode_url(text).unwrap()).unwrap()
}

#[test]
fn idn_12_1_development_mode_offers_an_internal_test_issuer() {
    let settings = IdentitySettings::check(raw(&development()), Environment::Test).unwrap();
    let issuer = settings.issuer_for("accipiter-dev").unwrap();
    assert_eq!(issuer.id().as_str(), "dev");
    let generated = DevelopmentIssuer::generate(&settings, &SeededRandomness::new(1)).unwrap();
    assert_eq!(generated.unwrap().issuer_id().as_str(), "dev");
}

#[test]
fn idn_12_2_development_mode_is_on_only_with_dev_issuer() {
    let off = IdentitySettings::check(raw(CONFIGURATION), Environment::Test).unwrap();
    assert_eq!(off.installation_transport(), InstallationTransport::Https);
    assert!(off.issuer_for("accipiter-dev").is_none());
    let none = DevelopmentIssuer::generate(&off, &SeededRandomness::new(1)).unwrap();
    assert!(none.is_none());
    let on = IdentitySettings::check(raw(&development()), Environment::Development).unwrap();
    assert_eq!(
        on.installation_transport(),
        InstallationTransport::Development
    );
}

#[test]
fn idn_12_3_development_issuer_is_refused_in_production() {
    // Attack catalog, row 37.
    let expected = vec![(
        "identity.dev_issuer".to_owned(),
        ConfigurationProblem::DevelopmentIssuerInProduction,
    )];
    assert_eq!(problems(&development(), Environment::Production), expected);
    assert_eq!(
        IdentitySettings::from_raw(raw(&development()))
            .unwrap_err()
            .to_string(),
        "identity.dev_issuer: development issuer not allowed in production"
    );
}

#[test]
fn idn_12_8_a_declared_issuer_may_not_take_the_name_of_the_test_issuer() {
    let text = development()
        .replacen("id = \"company\"", "id = \"dev\"", 1)
        .replacen(PARTNERS, "accipiter-dev", 1);
    assert_eq!(
        problems(&text, Environment::Test),
        vec![
            (
                "identity.issuers[0].id".to_owned(),
                ConfigurationProblem::RepeatedIdentifier
            ),
            (
                "identity.issuers[1].issuer".to_owned(),
                ConfigurationProblem::HttpsRequired
            ),
            (
                "identity.issuers[1].issuer".to_owned(),
                ConfigurationProblem::RepeatedIssuer
            ),
        ]
    );
}

#[test]
fn idn_2_4_issuer_addresses_use_https_outside_development_mode() {
    let text = CONFIGURATION
        .replacen(
            "https://login.test.example/realms/internal",
            "http://login.test.example/i",
            1,
        )
        .replacen(
            "advertise = false",
            "advertise = false\njwks_uri = \"http://keys.test.example/certs\"",
            1,
        );
    assert_eq!(
        problems(&text, Environment::Test),
        vec![
            (
                "identity.issuers[0].issuer".to_owned(),
                ConfigurationProblem::HttpsRequired
            ),
            (
                "identity.issuers[1].jwks_uri".to_owned(),
                ConfigurationProblem::HttpsRequired
            ),
        ]
    );
    let development = text.replacen("[identity]\n", "[identity]\ndev_issuer = true\n", 1);
    assert!(IdentitySettings::check(raw(&development), Environment::Test).is_ok());
}

#[test]
fn idn_12_5_keys_are_generated_from_the_randomness_at_every_start() {
    let (validator, token) = issued(r#"{"subject":"alice"}"#, 1);
    assert!(
        validator
            .validate(&AccessToken::new(token.clone()), None, at(NOW))
            .is_ok()
    );
    let (other, _) = issued(r#"{"subject":"alice"}"#, 2);
    assert_eq!(
        other.validate(&AccessToken::new(token), None, at(NOW)),
        Err(IdentityRejection::SignatureInvalid)
    );
}

#[test]
fn idn_12_6_tokens_of_the_test_issuer_pass_through_idn_3() {
    let (validator, token) = issued(r#"{"subject":"alice","lifetime_seconds":60}"#, 1);
    let token = AccessToken::new(token);
    assert!(validator.validate(&token, None, at(NOW + 59)).is_ok());
    assert_eq!(
        validator.validate(&token, None, at(NOW + 60 + 60)),
        Err(IdentityRejection::TokenExpired)
    );
}

#[test]
fn idn_12_8_the_test_issuer_and_its_tokens_have_fixed_properties() {
    let body = r#"{"subject":"alice","scopes":["accipiter:query","accipiter:admin","other"],"roles":["analyst"],"attributes":{"zone":"north","level":[1,2]},"lifetime_seconds":120}"#;
    let (validator, token) = issued(body, 1);
    let header = part(&token, 0);
    assert_eq!(
        header,
        json!({"alg": "EdDSA", "kid": "dev", "typ": "at+jwt"})
    );
    let claims = part(&token, 1);
    assert_eq!(claims["iss"], "accipiter-dev");
    assert_eq!(claims["aud"], RESOURCE);
    assert_eq!(claims["iat"], NOW);
    assert_eq!(claims["exp"], NOW + 120);
    assert_eq!(claims["scope"], "accipiter:query accipiter:admin other");
    assert_eq!(claims["roles"], json!(["analyst"]));
    assert_eq!(claims["zone"], "north");
    assert_eq!(claims["jti"].as_str().unwrap().len(), 36);
    let validated = validator
        .validate(&AccessToken::new(token), None, at(NOW))
        .unwrap();
    let identity = validated.identity;
    assert_eq!(identity.issuer_id.as_str(), "dev");
    assert_eq!(identity.user_type, UserType::Internal);
    assert_eq!(identity.lane.as_str(), "screen");
    assert_eq!(
        identity.scopes.into_iter().collect::<Vec<_>>(),
        [Scope::Query, Scope::Admin]
    );
    assert_eq!(validated.events.len(), 1);
    assert_eq!(identity.roles.into_iter().collect::<Vec<_>>(), ["analyst"]);
    assert_eq!(
        identity.attributes.keys().collect::<Vec<_>>(),
        ["level", "zone"]
    );
    let dev = IdentitySettings::check(raw(&development()), Environment::Test).unwrap();
    let issuer = &dev.issuers()[0];
    assert_eq!(
        (issuer.id().as_str(), issuer.issuer()),
        ("dev", "accipiter-dev")
    );
    assert!(!issuer.advertise());
    assert_eq!(issuer.audience(), RESOURCE);
}
