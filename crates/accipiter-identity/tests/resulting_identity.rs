//! The identity of a valid token: scopes, roles, attributes, actor and user type.

#![cfg(test)]

mod common;

use accipiter_identity::{GRANT_AUTHENTICATED_TO_ALL, JwtValidator};
use accipiter_ports::{
    AccessToken, DroppedScope, IdentityRejection, Scope, SecurityEvent, TokenValidator, UserType,
};
use common::*;
use serde_json::json;

fn partner_token(changes: &serde_json::Value) -> String {
    let mut claims = claims_with(&json!({"iss": PARTNERS, "aud": PARTNERS_AUDIENCE}));
    for (name, value) in changes.as_object().unwrap() {
        claims[name] = value.clone();
    }
    token(&partner_signer(), &header("EdDSA", "partner-1"), &claims)
}

#[test]
fn idn_5_1_a_valid_token_yields_every_field_of_the_identity() {
    let claims = claims_with(&json!({
        "jti": "token-7", "client_id": "bi-portal",
        "realm_access": {"roles": ["bi-analyst"]}, "zone": "north",
    }));
    let identity = validate(&company_token(&claims)).unwrap().identity;
    assert_eq!(identity.issuer_id.as_str(), "company");
    assert_eq!(identity.subject.as_str(), "alice");
    assert_eq!(identity.user_type, UserType::Internal);
    assert_eq!(identity.lane.as_str(), "screen");
    assert_eq!(
        identity.scopes.iter().copied().collect::<Vec<_>>(),
        [Scope::Query]
    );
    assert_eq!(identity.roles.iter().collect::<Vec<_>>(), ["zone_analyst"]);
    assert_eq!(identity.attributes.get("zone"), Some(&json!("north")));
    assert_eq!(identity.actor.as_deref(), Some("bi-portal"));
    assert_eq!(identity.token_id.as_deref(), Some("token-7"));
    assert_eq!(identity.expires_at, at(NOW + 600));
}

#[test]
fn idn_1_8_the_identity_carries_no_part_of_the_token() {
    let token = company_token(&claims_with(&json!({"jti": "token-8"})));
    let shown = format!("{:?}", validate(&token).unwrap());
    for part in token.split('.') {
        assert!(!shown.contains(part));
    }
    assert!(shown.contains("token-8"));
}

#[test]
fn idn_5_3_other_components_receive_only_the_identity() {
    let validated = validate(&company_token(&claims())).unwrap();
    let identity = validated.identity.clone();
    assert_eq!(validated.identity, identity);
    assert_eq!(identity.menura_subject(), "company:alice");
}

#[test]
fn idn_2_5_the_same_sub_in_two_issuers_is_two_different_identities() {
    let company = validate(&company_token(&claims())).unwrap().identity;
    let partner = validate(&partner_token(&json!({}))).unwrap().identity;
    assert_eq!(company.subject, partner.subject);
    assert_ne!(company.issuer_id, partner.issuer_id);
    assert_ne!(company.menura_subject(), partner.menura_subject());
}

#[test]
fn idn_6_3_a_dropped_scope_yields_the_event_and_the_effective_scopes() {
    let validated = validate(&partner_token(
        &json!({"scope": "accipiter:admin accipiter:query accipiter:admin"}),
    ))
    .unwrap();
    assert_eq!(
        validated
            .identity
            .scopes
            .iter()
            .copied()
            .collect::<Vec<_>>(),
        [Scope::Query]
    );
    assert_eq!(
        validated.events,
        [SecurityEvent::ScopeAboveCeiling(DroppedScope::Service(
            Scope::Admin
        ))]
    );
    assert_eq!(validated.events[0].code(), "ACC_IDN_SCOPE_ABOVE_CEILING");
}

#[test]
fn idn_6_3_a_foreign_scope_is_dropped_without_keeping_its_text() {
    let validated = validate(&company_token(&claims_with(
        &json!({"scope": "openid accipiter:query"}),
    )))
    .unwrap();
    assert_eq!(validated.identity.scopes.len(), 1);
    assert_eq!(
        validated.events,
        [SecurityEvent::ScopeAboveCeiling(DroppedScope::Foreign)]
    );
    assert!(!format!("{validated:?}").contains("openid"));
}

#[test]
fn idn_6_1_the_scopes_of_the_service_are_read_exactly() {
    let validated = validate(&company_token(&claims_with(
        &json!({"scope": "accipiter:discover  ACCIPITER:QUERY"}),
    )))
    .unwrap();
    assert_eq!(
        validated
            .identity
            .scopes
            .iter()
            .copied()
            .collect::<Vec<_>>(),
        [Scope::Discover]
    );
    assert_eq!(validated.events.len(), 1);
}

#[test]
fn idn_6_2_scopes_come_from_the_declared_claim() {
    let text = CONFIGURATION.replacen(
        "advertise = false",
        "advertise = false\nscope_claim = \"scp\"",
        1,
    );
    let validator = JwtValidator::new(settings_of(&text), keys());
    let token = AccessToken::new(partner_token(
        &json!({"scope": null, "scp": "accipiter:discover"}),
    ));
    let identity = validator.validate(&token, None, at(NOW)).unwrap().identity;
    assert_eq!(
        identity.scopes.iter().copied().collect::<Vec<_>>(),
        [Scope::Discover]
    );
    let not_text = company_token(&claims_with(&json!({"scope": ["accipiter:query"]})));
    assert_eq!(
        rejection(&not_text),
        accipiter_ports::IdentityRejection::TokenMalformed
    );
}

#[test]
fn idn_6_5_a_token_with_no_scopes_answers_insufficient_scope_everywhere() {
    let identity = validate(&company_token(&claims_with(&json!({"scope": null}))))
        .unwrap()
        .identity;
    assert!(identity.scopes.is_empty());
    for scope in Scope::ALL {
        assert_eq!(
            identity.require_scope(scope).unwrap_err().code(),
            "ACC_IDN_SCOPE_INSUFFICIENT"
        );
    }
}

#[test]
fn idn_6_4_admin_without_query_requesting_a_query_answers_403() {
    let identity = validate(&company_token(&claims_with(
        &json!({"scope": "accipiter:admin"}),
    )))
    .unwrap()
    .identity;
    assert!(identity.require_scope(Scope::Admin).is_ok());
    assert!(identity.require_scope(Scope::Query).is_err());
}

#[test]
fn idn_6_6_each_function_checks_the_scope_it_requires() {
    let identity = validate(&company_token(&claims())).unwrap().identity;
    assert!(identity.require_scope(Scope::Query).is_ok());
    assert_eq!(
        identity
            .require_scope(Scope::Discover)
            .unwrap_err()
            .required,
        Scope::Discover
    );
}

#[test]
fn idn_7_1_roles_follow_the_mapping_table() {
    let claims = claims_with(&json!({"realm_access": {"roles": ["bi-analyst", "auditor"]}}));
    let identity = validate(&company_token(&claims)).unwrap().identity;
    assert_eq!(
        identity.roles.iter().collect::<Vec<_>>(),
        ["auditor", "zone_analyst"]
    );
    let malformed = company_token(&claims_with(&json!({"realm_access": {"roles": "auditor"}})));
    assert_eq!(
        rejection(&malformed),
        accipiter_ports::IdentityRejection::TokenMalformed
    );
}

#[test]
fn idn_7_2_attributes_come_only_from_the_validated_token() {
    let identity = validate(&company_token(&claims_with(&json!({"zone": "north"}))))
        .unwrap()
        .identity;
    assert_eq!(identity.attributes.get("zone"), Some(&json!("north")));
    let unmapped = validate(&company_token(&claims_with(&json!({"region": "south"}))))
        .unwrap()
        .identity;
    assert!(!unmapped.attributes.contains_key("region"));
}

#[test]
fn idn_7_3_a_role_outside_roles_allow_is_dropped() {
    let claims = claims_with(&json!({"realm_access": {"roles": ["administrator", "auditor"]}}));
    let validated = validate(&company_token(&claims)).unwrap();
    assert_eq!(
        validated.identity.roles.iter().collect::<Vec<_>>(),
        ["auditor"]
    );
    assert_eq!(validated.events, []);
}

#[test]
fn idn_7_4_attribute_values_are_passed_unconverted() {
    let claims = claims_with(&json!({"zone": 7, "profile": {"level": {"rank": [1, "two"]}}}));
    let identity = validate(&company_token(&claims)).unwrap().identity;
    assert_eq!(identity.attributes.get("zone"), Some(&json!(7)));
    assert_eq!(
        identity.attributes.get("level"),
        Some(&json!({"rank": [1, "two"]}))
    );
}

#[test]
fn idn_7_5_a_missing_attribute_is_passed_as_missing_never_defaulted() {
    let identity = validate(&company_token(&claims())).unwrap().identity;
    assert!(identity.attributes.is_empty());
}

#[test]
fn idn_7_6_the_menura_subject_is_issuer_id_and_sub() {
    let identity = validate(&company_token(&claims_with(
        &json!({"sub": "s".repeat(200)}),
    )))
    .unwrap()
    .identity;
    assert_eq!(
        identity.menura_subject(),
        format!("company:{}", "s".repeat(200))
    );
    assert!(identity.menura_subject().chars().count() <= 256);
}

#[test]
fn idn_7_7_grant_authenticated_to_all_is_false() {
    const { assert!(!GRANT_AUTHENTICATED_TO_ALL) };
}

#[test]
fn idn_7_8_the_security_context_is_built_on_every_request() {
    let validator = validator();
    let north = AccessToken::new(company_token(&claims_with(&json!({
        "zone": "north", "realm_access": {"roles": ["bi-analyst"]}
    }))));
    let plain = AccessToken::new(company_token(&claims()));
    let first = validator.validate(&north, None, at(NOW)).unwrap().identity;
    assert!(!first.attributes.is_empty() && !first.roles.is_empty());
    let other = validator.validate(&plain, None, at(NOW)).unwrap().identity;
    assert!(
        other.attributes.is_empty() && other.roles.is_empty(),
        "nothing is kept from the request before"
    );
    let again = validator.validate(&north, None, at(NOW)).unwrap().identity;
    assert_eq!(again, first);
}

#[test]
fn idn_8_1_the_actor_comes_from_act_then_client_id_then_azp() {
    let actor = |changes| {
        validate(&company_token(&claims_with(&changes)))
            .unwrap()
            .identity
            .actor
    };
    let all = json!({"act": {"sub": "agent-1"}, "client_id": "portal", "azp": "web"});
    assert_eq!(actor(all).as_deref(), Some("agent-1"));
    assert_eq!(
        actor(json!({"client_id": "portal", "azp": "web"})).as_deref(),
        Some("portal")
    );
    assert_eq!(actor(json!({"azp": "web"})).as_deref(), Some("web"));
    assert_eq!(actor(json!({})), None);
    let malformed = company_token(&claims_with(&json!({"act": "agent-1"})));
    assert_eq!(
        rejection(&malformed),
        accipiter_ports::IdentityRejection::TokenMalformed
    );
}

#[test]
fn idn_8_2_a_different_actor_gives_the_same_authorization() {
    let first = validate(&company_token(&claims_with(
        &json!({"client_id": "portal", "zone": "north"}),
    )))
    .unwrap()
    .identity;
    let second = validate(&company_token(&claims_with(
        &json!({"client_id": "agent", "zone": "north"}),
    )))
    .unwrap()
    .identity;
    assert_ne!(first.actor, second.actor);
    assert_eq!(
        (
            &first.issuer_id,
            &first.subject,
            first.user_type,
            &first.scopes,
            &first.roles,
            &first.attributes
        ),
        (
            &second.issuer_id,
            &second.subject,
            second.user_type,
            &second.scopes,
            &second.roles,
            &second.attributes
        ),
    );
}

#[test]
fn idn_8_3_a_declared_machine_client_is_treated_as_a_machine() {
    let machine = validate(&company_token(&claims_with(
        &json!({"client_id": "weekly-report"}),
    )))
    .unwrap()
    .identity;
    assert_eq!(machine.user_type, UserType::Machine);
    let person = validate(&company_token(&claims_with(
        &json!({"client_id": "portal"}),
    )))
    .unwrap()
    .identity;
    assert_eq!(person.user_type, UserType::Internal);
    let partner = validate(&partner_token(&json!({"client_id": "weekly-report"})))
        .unwrap()
        .identity;
    assert_eq!(partner.user_type, UserType::External);
}

#[test]
fn idn_8_3_a_machine_token_outside_machine_clients_is_rejected() {
    let machine = company_token(&claims_with(
        &json!({"sub": "nightly-export", "client_id": "nightly-export"}),
    ));
    assert_eq!(
        rejection(&machine),
        accipiter_ports::IdentityRejection::MachineNotAllowed
    );
    let partner = partner_token(&json!({"sub": "partner-sync", "client_id": "partner-sync"}));
    assert_eq!(
        rejection(&partner),
        accipiter_ports::IdentityRejection::MachineNotAllowed
    );
    let declared = company_token(&claims_with(
        &json!({"sub": "weekly-report", "client_id": "weekly-report"}),
    ));
    assert_eq!(
        validate(&declared).unwrap().identity.user_type,
        UserType::Machine
    );
}

/// The company issuer with the Keycloak marker of service accounts (IDN-8.3).
fn validate_marked(claims: &serde_json::Value) -> Result<UserType, IdentityRejection> {
    let marker = "machine_clients = [\"weekly-report\"]\n\
                  machine_claim = \"preferred_username\"\n\
                  machine_claim_prefix = \"service-account-\"";
    let text = CONFIGURATION.replace("machine_clients = [\"weekly-report\"]", marker);
    let settings = settings_of(&text);
    let token = AccessToken::new(company_token(&claims_with(claims)));
    JwtValidator::new(settings, keys())
        .validate(&token, None, at(NOW))
        .map(|validated| validated.identity.user_type)
}

#[test]
fn idn_8_3_a_token_marked_by_machine_claim_outside_machine_clients_is_rejected() {
    let marked = json!({"client_id": "nightly-export",
                        "preferred_username": "service-account-nightly-export"});
    assert_eq!(
        validate_marked(&marked),
        Err(IdentityRejection::MachineNotAllowed)
    );
    let without_client = json!({"preferred_username": "service-account-nightly-export"});
    assert_eq!(
        validate_marked(&without_client),
        Err(IdentityRejection::MachineNotAllowed)
    );
    let person = json!({"client_id": "portal", "preferred_username": "alice"});
    assert_eq!(validate_marked(&person), Ok(UserType::Internal));
    let inner = json!({"client_id": "portal", "preferred_username": "alice-service-account-"});
    assert_eq!(validate_marked(&inner), Ok(UserType::Internal));
    assert_eq!(
        validate(&company_token(&claims_with(&marked)))
            .unwrap()
            .identity
            .user_type,
        UserType::Internal
    );
}

#[test]
fn idn_8_3_a_token_marked_by_machine_claim_in_machine_clients_is_a_machine() {
    let marked = json!({"client_id": "weekly-report",
                        "preferred_username": "service-account-weekly-report"});
    assert_eq!(validate_marked(&marked), Ok(UserType::Machine));
}

#[test]
fn idn_8_3_a_machine_claim_that_is_not_a_string_is_malformed() {
    for value in [
        json!(["service-account-x"]),
        json!(7),
        json!({"name": "x"}),
        json!(true),
    ] {
        let claims = json!({"client_id": "weekly-report", "preferred_username": value});
        assert_eq!(
            validate_marked(&claims),
            Err(IdentityRejection::TokenMalformed)
        );
    }
}

#[test]
fn idn_8_4_a_machine_has_its_own_roles_through_the_mapping_table() {
    let claims = claims_with(
        &json!({"client_id": "weekly-report", "realm_access": {"roles": ["bi-analyst"]}, "zone": "all"}),
    );
    let machine = validate(&company_token(&claims)).unwrap().identity;
    assert_eq!(machine.user_type, UserType::Machine);
    assert_eq!(machine.roles.iter().collect::<Vec<_>>(), ["zone_analyst"]);
    assert_eq!(machine.attributes.get("zone"), Some(&json!("all")));
}

#[test]
fn idn_8_5_an_agent_token_is_validated_like_any_other_and_records_the_actor() {
    let claims = claims_with(&json!({"act": {"sub": "agent-7", "act": {"sub": "orchestrator"}}}));
    let identity = validate(&company_token(&claims)).unwrap().identity;
    assert_eq!(identity.subject.as_str(), "alice");
    assert_eq!(identity.actor.as_deref(), Some("agent-7"));
}

/// Keys that a test can take away, as a rotation would, and that count their reads.
struct RemovableKeys(
    std::sync::Mutex<Option<accipiter_identity::StaticKeySource>>,
    std::sync::atomic::AtomicUsize,
);

impl accipiter_identity::KeySource for RemovableKeys {
    fn keys(
        &self,
        issuer: &accipiter_ports::IssuerId,
    ) -> Result<std::sync::Arc<accipiter_identity::KeySet>, accipiter_identity::KeysUnavailable>
    {
        self.1.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        self.0
            .lock()
            .unwrap()
            .as_ref()
            .ok_or(accipiter_identity::KeysUnavailable)?
            .keys(issuer)
    }
}

#[test]
fn idn_5_2_an_identity_is_not_reused_without_validating_again() {
    let token = AccessToken::new(company_token(&claims()));
    let keys = RemovableKeys(
        std::sync::Mutex::new(Some(keys())),
        std::sync::atomic::AtomicUsize::new(0),
    );
    let validator = JwtValidator::new(settings(), keys);
    let first = validator.validate(&token, None, at(NOW)).unwrap();
    assert_eq!(validator.validate(&token, None, at(NOW)).unwrap(), first);
    assert_eq!(
        validator
            .key_source()
            .1
            .load(std::sync::atomic::Ordering::SeqCst),
        2,
        "the signature is verified again; no result is kept"
    );
    *validator.key_source().0.lock().unwrap() = None;
    assert_eq!(
        validator.validate(&token, None, at(NOW)),
        Err(IdentityRejection::KeysUnavailable),
        "the identity validated before is not reused"
    );
    assert_eq!(
        self::validator().validate(&token, None, at(NOW + 3600)),
        Err(IdentityRejection::TokenExpired)
    );
}

/// The identity of `claims` when `company-assistant` is one of the `agent_clients`.
fn with_assistant(claims: &serde_json::Value) -> accipiter_ports::Identity {
    let machines = "machine_clients = [\"weekly-report\"]";
    let text = CONFIGURATION.replace(
        machines,
        &format!("{machines}\nagent_clients = [\"company-assistant\"]"),
    );
    let token = AccessToken::new(company_token(&claims_with(claims)));
    let validated = JwtValidator::new(settings_of(&text), keys()).validate(&token, None, at(NOW));
    validated.unwrap().identity
}

// Covers: behavior/limits/lanes-and-fairness.md#10
#[test]
fn lim_2_2_the_lane_of_an_external_issuer_is_external() {
    let external = CONFIGURATION.replace("lane = \"external\"", "lane = \"screen\"");
    let token = AccessToken::new(partner_token(&json!({"client_id": "weekly-report"})));
    let validated = JwtValidator::new(settings_of(&external), keys())
        .validate(&token, None, at(NOW))
        .unwrap();
    assert_eq!(validated.identity.lane.as_str(), "external");
}

// Covers: behavior/limits/lanes-and-fairness.md#19
#[test]
fn lim_2_2a_an_assistant_changes_the_lane_and_nothing_else() {
    let assistant = with_assistant(&json!({"client_id": "company-assistant"}));
    let person = with_assistant(&json!({"client_id": "portal"}));
    let without_client = with_assistant(&json!({}));
    assert_eq!(assistant.lane.as_str(), "agents");
    assert_eq!(person.lane.as_str(), "screen");
    assert_eq!(without_client.lane.as_str(), "screen");
    let mut expected = person.clone();
    expected.lane = assistant.lane.clone();
    expected.actor = assistant.actor.clone();
    assert_eq!(assistant, expected);
}

#[test]
fn lim_2_2_a_machine_goes_to_the_lane_of_the_agents() {
    let machine = with_assistant(&json!({"client_id": "weekly-report"}));
    assert_eq!(machine.user_type, UserType::Machine);
    assert_eq!(machine.lane.as_str(), "agents");
}
