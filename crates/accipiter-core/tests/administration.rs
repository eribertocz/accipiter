//! The administration of the model registry through the core: who may call it, the start and
//! end records, and the audit log down (ADM-1.1, ADM-1.2, AUD-2.2, AUD-3.5).

#![cfg(test)]

mod query_support;

use std::borrow::Cow;
use std::sync::atomic::Ordering;

use accipiter_core::{AdminAnswer, AdminReceived, ModelOperation};
use accipiter_ports::{
    AdminAction, AuditEvent, ModelDiagnostic, ModelRegistryError, RecordedIdentity, Scope, Status,
};
use query_support::{
    Harness, ORIGIN, RegistryCall, administrator, header, identity, registered_version,
};

fn received(harness: &Harness, action: &'static str, target: Option<&str>) -> AdminReceived {
    AdminReceived {
        request_id: harness.path.first_stages().start().unwrap(),
        action,
        target: target.map(str::to_owned),
    }
}

fn action(received: &AdminReceived, with_identity: bool) -> AdminAction {
    AdminAction {
        request_id: Some(received.request_id),
        identity: with_identity.then(|| RecordedIdentity::from(&administrator())),
        action: received.action.to_owned(),
        target: received.target.clone(),
        purge: None,
    }
}

fn error(code: &'static str) -> Status {
    Status::Error {
        code: Cow::Borrowed(code),
    }
}

#[test]
fn adm_1_2_an_action_is_recorded_before_it_is_applied_and_its_outcome_after() {
    let harness = Harness::new();
    let version = registered_version();
    let received = received(&harness, "adminProposeModel", Some(version.as_str()));
    let answer = harness
        .runtime
        .block_on(
            harness
                .path
                .administer(&received, &administrator(), ModelOperation::Propose),
        )
        .unwrap();
    let AdminAnswer::Entry(entry) = answer else {
        panic!("an entry");
    };
    assert_eq!(entry.version, version);
    assert_eq!(
        harness.registry.calls(),
        vec![RegistryCall {
            name: "propose",
            starts_before: 1
        }]
    );
    assert_eq!(
        harness.audit.events(),
        vec![
            AuditEvent::AdminStart(action(&received, true)),
            AuditEvent::AdminEnd {
                action: action(&received, true),
                status: Status::Ok
            },
        ]
    );
}

#[test]
fn adm_1_2_with_the_audit_log_down_nothing_is_applied() {
    let harness = Harness::new();
    harness.audit.unavailable.store(true, Ordering::SeqCst);
    let received = received(&harness, "adminActivateModel", Some(&"b".repeat(64)));
    let document = harness
        .runtime
        .block_on(
            harness
                .path
                .administer(&received, &administrator(), ModelOperation::Activate),
        )
        .unwrap_err();
    assert_eq!(document.code.as_str(), "ACC_AUD_UNAVAILABLE");
    assert_eq!(harness.registry.calls(), []);
    assert_eq!(harness.audit.events(), []);
}

#[test]
fn adm_1_2_a_refusal_of_the_registry_is_the_outcome_of_the_end_record() {
    let harness = Harness::new();
    *harness.registry.refusal.lock().unwrap() = Some(ModelRegistryError::NotProposed);
    let received = received(&harness, "adminApproveModel", Some(&"b".repeat(64)));
    let document = harness
        .runtime
        .block_on(
            harness
                .path
                .administer(&received, &administrator(), ModelOperation::Approve),
        )
        .unwrap_err();
    assert_eq!(document.code.as_str(), "ACC_ADM_MODEL_NOT_PROPOSED");
    assert_eq!(
        harness.audit.events(),
        vec![
            AuditEvent::AdminStart(action(&received, true)),
            AuditEvent::AdminEnd {
                action: action(&received, true),
                status: error("ACC_ADM_MODEL_NOT_PROPOSED")
            },
        ]
    );
}

#[test]
fn adm_1_2_a_target_that_is_not_a_version_names_no_model() {
    let harness = Harness::new();
    let received = received(&harness, "adminActivateModel", Some("energy-3"));
    let document = harness
        .runtime
        .block_on(
            harness
                .path
                .administer(&received, &administrator(), ModelOperation::Activate),
        )
        .unwrap_err();
    assert_eq!(document.code.as_str(), "ACC_ADM_MODEL_NOT_FOUND");
    assert_eq!(harness.registry.calls(), []);
}

#[test]
fn aud_3_5a_a_route_without_a_path_parameter_records_no_target() {
    let harness = Harness::new();
    let received = received(&harness, "adminListModels", None);
    let answer = harness
        .runtime
        .block_on(
            harness
                .path
                .administer(&received, &administrator(), ModelOperation::List),
        )
        .unwrap();
    assert!(matches!(answer, AdminAnswer::Models(models) if models.len() == 1));
    let events = harness.audit.events();
    let AuditEvent::AdminStart(start) = &events[0] else {
        panic!("a start record");
    };
    assert_eq!(start.action, "adminListModels");
    assert_eq!(start.target, None);
}

#[test]
fn adm_1_2_a_registration_answers_created() {
    let harness = Harness::new();
    let received = received(&harness, "adminRegisterModel", None);
    let operation = ModelOperation::Register {
        model: "model".to_owned(),
        label: Some("release 4".to_owned()),
    };
    let answer = harness
        .runtime
        .block_on(
            harness
                .path
                .administer(&received, &administrator(), operation),
        )
        .unwrap();
    assert!(matches!(answer, AdminAnswer::Created(_)));
}

#[test]
fn aud_2_2_an_invalid_token_is_the_one_end_record_of_the_admin_request() {
    let harness = Harness::new();
    let received = received(&harness, "adminListModels", None);
    let identified = harness.runtime.block_on(harness.path.identify_admin(
        &received,
        ORIGIN,
        header("forged"),
    ));
    assert!(identified.is_err());
    assert_eq!(
        harness.audit.events(),
        vec![AuditEvent::AdminEnd {
            action: action(&received, false),
            status: error("ACC_IDN_SIGNATURE_INVALID")
        }]
    );
}

#[test]
fn adm_1_1_administering_requires_the_admin_scope() {
    let harness = Harness::new();
    let received = received(&harness, "adminActivateModel", Some("energy-3"));
    let caller = identity();
    let checked = harness.runtime.block_on(harness.path.require_admin_scopes(
        &received,
        &caller,
        &[Scope::Admin],
    ));
    assert_eq!(checked.unwrap_err().code(), "ACC_IDN_SCOPE_INSUFFICIENT");
    let events = harness.audit.events();
    assert_eq!(events.len(), 1);
    let AuditEvent::AdminEnd { action, status } = &events[0] else {
        panic!("an end record");
    };
    assert_eq!(status, &error("ACC_IDN_SCOPE_INSUFFICIENT"));
    assert_eq!(action.identity, Some(RecordedIdentity::from(&caller)));
    let admitted = harness.runtime.block_on(harness.path.require_admin_scopes(
        &received,
        &administrator(),
        &[Scope::Admin],
    ));
    assert!(admitted.is_ok());
}

#[test]
fn adm_3_1_an_invalid_model_answers_the_diagnostics_of_menura() {
    let harness = Harness::new();
    *harness.registry.refusal.lock().unwrap() =
        Some(ModelRegistryError::Invalid(vec![ModelDiagnostic {
            code: "E0-READ-01".to_owned(),
            message: "The model is not valid YAML.".to_owned(),
        }]));
    let received = received(&harness, "adminRegisterModel", None);
    let operation = ModelOperation::Register {
        model: "model".to_owned(),
        label: None,
    };
    let document = harness
        .runtime
        .block_on(
            harness
                .path
                .administer(&received, &administrator(), operation),
        )
        .unwrap_err();
    assert_eq!(document.code.as_str(), "ACC_ADM_MODEL_INVALID");
    let diagnostics = document.diagnostics.unwrap();
    assert_eq!(diagnostics.len(), 1);
    assert_eq!(diagnostics[0].code.as_str(), "E0-READ-01");
    assert_eq!(
        diagnostics[0].message.as_str(),
        "The model is not valid YAML."
    );
}
