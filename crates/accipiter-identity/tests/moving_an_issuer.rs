//! Moving an issuer to another address (IDN-2.4b): the identity of its users is the pair
//! (issuer `id`, `sub`), so it survives the move, and tokens of the old address no longer match
//! (IDN-2.3).

#![cfg(test)]

mod common;

use accipiter_identity::{IdentitySettings, JwtValidator};
use accipiter_ports::{AccessToken, IdentityRejection, TokenValidator, ValidatedIdentity};
use common::*;
use serde_json::json;

/// The address the company issuer moves to: another computer.
const MOVED: &str = "https://login.office.test.example/realms/internal";

/// The validator of the configuration after the move: the same `id`, another `issuer`.
fn moved_validator() -> JwtValidator<accipiter_identity::StaticKeySource> {
    let text = CONFIGURATION.replacen(COMPANY, MOVED, 1);
    JwtValidator::new(IdentitySettings::from_raw(raw(&text)).unwrap(), keys())
}

fn validate_moved(token: &str) -> Result<ValidatedIdentity, IdentityRejection> {
    moved_validator().validate(&AccessToken::new(token.to_owned()), None, at(NOW))
}

#[test]
fn idn_2_4b_a_moved_issuer_keeps_the_identity_of_its_users() {
    let before = validate(&company_token(&claims())).unwrap().identity;
    let after = validate_moved(&company_token(&claims_with(&json!({"iss": MOVED}))))
        .unwrap()
        .identity;
    assert_eq!(before.issuer_id.as_str(), "company");
    assert_eq!(after.issuer_id, before.issuer_id);
    assert_eq!(after.subject, before.subject);
    assert_eq!(after.menura_subject(), before.menura_subject());
}

#[test]
fn idn_2_4b_tokens_of_the_old_address_are_rejected_after_the_move() {
    assert_eq!(
        validate_moved(&company_token(&claims())).unwrap_err(),
        IdentityRejection::IssuerUnknown
    );
}
