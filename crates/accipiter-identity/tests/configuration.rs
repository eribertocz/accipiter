//! The configuration of trusted issuers (IDN-2, IDN-3.4, IDN-3.8, IDN-7.6, IDN-8.3).

#![cfg(test)]

mod common;

use accipiter_identity::{Algorithm, ConfigurationProblem, IdentitySettings, KeySet};
use accipiter_ports::{Scope, UserType};
use common::*;

fn problem(text: &str) -> (String, ConfigurationProblem) {
    let error = IdentitySettings::from_raw(raw(text)).unwrap_err();
    assert_eq!(error.code(), "ACC_ADM_CONFIG_INVALID");
    (error.key().to_owned(), error.problem())
}

fn with_partner_line(line: &str) -> String {
    CONFIGURATION.replacen(
        "advertise = false",
        &format!("advertise = false\n{line}"),
        1,
    )
}

#[test]
fn idn_2_2_each_issuer_declares_its_settings() {
    let settings = settings();
    assert_eq!(settings.resource(), RESOURCE);
    let [company, partners] = settings.issuers() else {
        panic!("two issuers")
    };
    assert_eq!(company.id().as_str(), "company");
    assert_eq!(company.issuer(), COMPANY);
    assert!(company.advertise());
    assert_eq!(company.audience(), RESOURCE);
    assert_eq!(partners.audience(), PARTNERS_AUDIENCE);
    assert!(!partners.advertise());
    assert_eq!(
        settings
            .issuer_for(PARTNERS)
            .map(|issuer| issuer.id().as_str()),
        Some("partners")
    );
    let identity = validate(&company_token(&claims())).unwrap().identity;
    assert_eq!(
        (identity.user_type, identity.lane.as_str()),
        (UserType::Internal, "screen")
    );
}

#[test]
fn idn_2_2_an_unknown_key_is_rejected_naming_the_key() {
    let text = with_partner_line("colour = \"blue\"");
    let error = toml::from_str::<toml::Table>(&text).unwrap()["identity"].clone();
    let error = error
        .try_into::<accipiter_identity::RawIdentitySection>()
        .unwrap_err();
    assert!(error.to_string().contains("colour"));
}

#[test]
fn idn_2_6_an_external_issuer_with_a_privileged_scope_does_not_start() {
    for scope in ["accipiter:audit", "accipiter:operate", "accipiter:admin"] {
        let text = CONFIGURATION.replace(
            "max_scopes = [\"accipiter:discover\", \"accipiter:query\"]",
            &format!("max_scopes = [\"accipiter:discover\", \"{scope}\"]"),
        );
        let expected = (
            "identity.issuers[1].max_scopes".to_owned(),
            ConfigurationProblem::PrivilegedScopeInExternalIssuer,
        );
        assert_eq!(problem(&text), expected, "{scope}");
    }
    let unknown = CONFIGURATION.replace(
        "\"accipiter:query\"]\nexpected",
        "\"accipiter:read\"]\nexpected",
    );
    assert_eq!(problem(&unknown).1, ConfigurationProblem::UnknownScope);
}

#[test]
fn idn_2_7_two_issuers_with_the_same_address_are_a_configuration_error() {
    let text = CONFIGURATION.replace(
        &format!("issuer = \"{PARTNERS}\""),
        &format!("issuer = \"{COMPANY}\""),
    );
    assert_eq!(
        problem(&text),
        (
            "identity.issuers[1].issuer".to_owned(),
            ConfigurationProblem::RepeatedIssuer
        )
    );
    let same_id = CONFIGURATION.replace("id = \"partners\"", "id = \"company\"");
    assert_eq!(
        problem(&same_id).1,
        ConfigurationProblem::RepeatedIdentifier
    );
}

#[test]
fn idn_3_4_none_symmetric_and_unknown_algorithms_cannot_be_configured() {
    for (name, expected) in [
        ("none", ConfigurationProblem::ForbiddenAlgorithm),
        ("HS256", ConfigurationProblem::ForbiddenAlgorithm),
        ("HS384", ConfigurationProblem::ForbiddenAlgorithm),
        ("HS512", ConfigurationProblem::ForbiddenAlgorithm),
        ("RS512", ConfigurationProblem::UnknownAlgorithm),
    ] {
        let text = CONFIGURATION.replace(
            "algorithms = [\"EdDSA\"]",
            &format!("algorithms = [\"EdDSA\", \"{name}\"]"),
        );
        assert_eq!(
            problem(&text),
            ("identity.issuers[1].algorithms".to_owned(), expected),
            "{name}"
        );
    }
}

#[test]
fn idn_3_4_the_default_algorithms_are_rs256_ps256_es256_and_eddsa() {
    assert_eq!(
        Algorithm::DEFAULT,
        [
            Algorithm::Rs256,
            Algorithm::Ps256,
            Algorithm::Es256,
            Algorithm::EdDsa
        ]
    );
    assert!(validate(&token(rsa(), &header("PS256", "rsa-1"), &claims())).is_ok());
}

#[test]
fn idn_3_8_a_clock_tolerance_above_300_s_is_a_configuration_error() {
    let accepted = with_partner_line("clock_tolerance_seconds = 300");
    assert!(IdentitySettings::from_raw(raw(&accepted)).is_ok());
    let refused = with_partner_line("clock_tolerance_seconds = 301");
    assert_eq!(
        problem(&refused),
        (
            "identity.issuers[1].clock_tolerance_seconds".to_owned(),
            ConfigurationProblem::ClockToleranceTooLarge
        )
    );
}

#[test]
fn idn_7_6_an_issuer_id_longer_than_32_characters_is_a_configuration_error() {
    let text = CONFIGURATION.replace("id = \"partners\"", &format!("id = \"{}\"", "p".repeat(33)));
    assert_eq!(
        problem(&text),
        (
            "identity.issuers[1].id".to_owned(),
            ConfigurationProblem::IdentifierTooLong
        )
    );
    let text = CONFIGURATION.replace("id = \"partners\"", &format!("id = \"{}\"", "p".repeat(32)));
    assert!(IdentitySettings::from_raw(raw(&text)).is_ok());
}

#[test]
fn idn_8_3_machine_clients_in_an_external_issuer_need_allow_external_machines() {
    let refused = with_partner_line("machine_clients = [\"partner-sync\"]");
    assert_eq!(
        problem(&refused),
        (
            "identity.issuers[1].machine_clients".to_owned(),
            ConfigurationProblem::MachineClientsNotAllowed
        )
    );
    let allowed =
        with_partner_line("machine_clients = [\"partner-sync\"]\nallow_external_machines = true");
    assert!(IdentitySettings::from_raw(raw(&allowed)).is_ok());
}

#[test]
fn idn_8_3_machine_claim_and_machine_claim_prefix_are_declared_together() {
    let only_claim = with_partner_line("machine_claim = \"preferred_username\"");
    assert_eq!(
        problem(&only_claim),
        (
            "identity.issuers[1].machine_claim_prefix".to_owned(),
            ConfigurationProblem::Required
        )
    );
    let only_prefix = with_partner_line("machine_claim_prefix = \"service-account-\"");
    assert_eq!(
        problem(&only_prefix),
        (
            "identity.issuers[1].machine_claim".to_owned(),
            ConfigurationProblem::Required
        )
    );
    assert_eq!(ConfigurationProblem::Required.message(), "required");
    assert_eq!(ConfigurationProblem::Required.rule(), "ADM-2.9");
    let both = with_partner_line(
        "machine_claim = \"preferred_username\"\nmachine_claim_prefix = \"service-account-\"",
    );
    assert!(IdentitySettings::from_raw(raw(&both)).is_ok());
}

#[test]
fn idn_2_2_functions_of_later_versions_are_refused_rather_than_ignored() {
    let introspection =
        format!("{CONFIGURATION}\n[identity.issuers.introspection]\nclient_id = \"accipiter\"\n");
    assert_eq!(
        problem(&introspection).0,
        "identity.issuers[1].introspection"
    );
}

#[test]
fn idn_10_2_none_and_dpop_are_accepted() {
    for constraint in ["none", "dpop"] {
        let text = with_partner_line(&format!("sender_constraint = \"{constraint}\""));
        assert!(
            IdentitySettings::from_raw(raw(&text)).is_ok(),
            "{constraint}"
        );
    }
}

#[test]
fn idn_10_6_mtls_is_a_configuration_problem() {
    let mtls = with_partner_line("sender_constraint = \"mtls\"");
    assert_eq!(
        problem(&mtls),
        (
            "identity.issuers[1].sender_constraint".to_owned(),
            ConfigurationProblem::NotAvailableInThisVersion
        )
    );
    let refused = IdentitySettings::from_raw(raw(&mtls)).unwrap_err();
    assert_eq!(
        refused.to_string(),
        "identity.issuers[1].sender_constraint: not yet available"
    );
}

#[test]
fn idn_1_4_only_public_key_material_is_read() {
    let mut private = company_signer().jwk("ed-1");
    private["d"] = serde_json::json!("cHJpdmF0ZS1zZWVkLXRoYXQtbXVzdC1ub3QtYmUta2VwdA");
    let set =
        KeySet::from_json(&serde_json::to_vec(&serde_json::json!({"keys": [private]})).unwrap())
            .unwrap();
    assert_eq!(set.len(), 1);
    assert!(!format!("{set:?}").contains("cHJpdmF0ZS1"));
    assert!(
        Scope::ALL
            .iter()
            .all(|scope| scope.name().starts_with("accipiter:"))
    );
}

#[test]
fn idn_2_7_configuration_problems_carry_the_messages_of_the_report() {
    let cases = [
        (
            ConfigurationProblem::PrivilegedScopeInExternalIssuer,
            "scope not allowed for an external issuer",
        ),
        (
            ConfigurationProblem::RepeatedIssuer,
            "issuer address declared twice",
        ),
        (
            ConfigurationProblem::RepeatedIdentifier,
            "issuer identifier declared twice",
        ),
        (
            ConfigurationProblem::ForbiddenAlgorithm,
            "algorithm not allowed",
        ),
        (
            ConfigurationProblem::UnknownAlgorithm,
            "algorithm not allowed",
        ),
        (
            ConfigurationProblem::ClockToleranceTooLarge,
            "clock tolerance above 300 seconds",
        ),
        (
            ConfigurationProblem::IdentifierTooLong,
            "identifier longer than 32 characters",
        ),
        (
            ConfigurationProblem::MachineClientsNotAllowed,
            "machine clients not allowed for an external issuer",
        ),
        (
            ConfigurationProblem::NotAvailableInThisVersion,
            "not yet available",
        ),
    ];
    for (problem, message) in cases {
        assert_eq!(problem.message(), message);
    }
    let text = CONFIGURATION.replace("id = \"partners\"", "id = \"company\"");
    let error = IdentitySettings::from_raw(raw(&text)).unwrap_err();
    assert_eq!(
        error.to_string(),
        "identity.issuers[1].id: issuer identifier declared twice"
    );
}
