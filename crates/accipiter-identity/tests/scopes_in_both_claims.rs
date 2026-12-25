//! `scopes_in_both_claims`: only the scopes that are both in `scope` and in the claim of
//! `scope_claim` (IDN-6.2a).

#![cfg(test)]

mod common;

use accipiter_identity::{ConfigurationProblem, Environment, JwtValidator};
use accipiter_ports::{
    AccessToken, DroppedScope, IdentityRejection, Scope, SecurityEvent, TokenValidator,
    ValidatedIdentity,
};
use common::*;
use serde_json::{Value, json};

/// The configuration of the tests with `keys` in the company issuer, whose ceiling leaves out
/// `accipiter:operate` and `accipiter:audit`.
fn configuration(keys: &str) -> String {
    CONFIGURATION.replacen(
        "advertise = true\n",
        &format!("advertise = true\n{keys}"),
        1,
    )
}

/// What a token whose claims change with `changes` gives when both claims count.
fn validated(changes: &Value) -> Result<ValidatedIdentity, IdentityRejection> {
    let text = configuration("scope_claim = \"permissions\"\nscopes_in_both_claims = true\n");
    let token = AccessToken::new(company_token(&claims_with(changes)));
    JwtValidator::new(settings_of(&text), keys()).validate(&token, None, at(NOW))
}

/// The scopes and the events of such a token.
fn granted(changes: &Value) -> (Vec<Scope>, Vec<SecurityEvent>) {
    let validated = validated(changes).unwrap();
    let scopes = validated.identity.scopes.into_iter().collect();
    (scopes, validated.events)
}

// Covers: behavior/identity/attack-catalog.md#50
#[test]
fn idn_6_2a_only_the_scope_asked_for_the_token_is_granted() {
    let four = "accipiter:discover accipiter:query accipiter:admin accipiter:operate";
    let changes = json!({"scope": "accipiter:discover", "permissions": four});
    assert_eq!(granted(&changes), (vec![Scope::Discover], vec![]));
}

// Covers: behavior/identity/attack-catalog.md#51
#[test]
fn idn_6_2a_a_scope_of_only_one_claim_is_not_granted_and_records_nothing() {
    let changes = json!({"scope": "accipiter:admin", "permissions": "accipiter:query"});
    assert_eq!(granted(&changes), (vec![], vec![]));
    let foreign = json!({"scope": "openid accipiter:query", "permissions": "accipiter:query"});
    assert_eq!(granted(&foreign), (vec![Scope::Query], vec![]));
}

// Covers: behavior/identity/attack-catalog.md#52
#[test]
fn idn_6_2a_a_token_without_one_of_the_claims_has_no_scope() {
    for changes in [
        json!({"scope": null, "permissions": "accipiter:query"}),
        json!({"scope": "accipiter:query"}),
        json!({"scope": null}),
    ] {
        let validated = validated(&changes).unwrap();
        assert_eq!(validated.events, [], "{changes}");
        for scope in Scope::ALL {
            let refused = validated.identity.require_scope(scope).unwrap_err();
            assert_eq!(refused.code(), "ACC_IDN_SCOPE_INSUFFICIENT", "{changes}");
        }
    }
}

#[test]
fn idn_6_2a_the_ceiling_applies_to_what_is_in_both_claims() {
    let both = "accipiter:query accipiter:operate openid accipiter:operate";
    let above = |scope| SecurityEvent::ScopeAboveCeiling(scope);
    assert_eq!(
        granted(&json!({"scope": both, "permissions": both})),
        (
            vec![Scope::Query],
            vec![
                above(DroppedScope::Service(Scope::Operate)),
                above(DroppedScope::Foreign)
            ]
        )
    );
}

#[test]
fn idn_6_2a_either_claim_of_another_json_type_is_malformed() {
    for changes in [
        json!({"scope": null, "permissions": ["accipiter:query"]}),
        json!({"scope": ["accipiter:query"]}),
    ] {
        let rejected = validated(&changes).unwrap_err();
        assert_eq!(rejected, IdentityRejection::TokenMalformed, "{changes}");
    }
}

#[test]
fn idn_6_2a_the_setting_requires_another_claim() {
    for keys in ["", "scope_claim = \"scope\"\n"] {
        let text = configuration(&format!("{keys}scopes_in_both_claims = true\n"));
        let problems = checked(raw(&text), Environment::Production).unwrap_err();
        assert_eq!(problems.len(), 1);
        assert_eq!(problems[0].key(), "identity.issuers[0].scope_claim");
        assert_eq!(problems[0].problem(), ConfigurationProblem::Required);
    }
}

#[test]
fn idn_6_2a_without_the_setting_only_the_declared_claim_counts() {
    for keys in ["", "scopes_in_both_claims = false\n"] {
        let text = configuration(&format!("scope_claim = \"permissions\"\n{keys}"));
        let claims = json!({"scope": "accipiter:admin", "permissions": "accipiter:query"});
        let token = AccessToken::new(company_token(&claims_with(&claims)));
        let validated = JwtValidator::new(settings_of(&text), common::keys())
            .validate(&token, None, at(NOW))
            .unwrap();
        let scopes: Vec<Scope> = validated.identity.scopes.into_iter().collect();
        assert_eq!(scopes, [Scope::Query]);
    }
}
