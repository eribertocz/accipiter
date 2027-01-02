//! Stages 2 to 6 of the data request path, with test implementations of the interfaces.

#![cfg(test)]

mod query_support;

use std::sync::atomic::Ordering;

use accipiter_contracts::documents::error::{ErrorClass, ErrorSource};
use accipiter_contracts::documents::request::RequestForm;
use accipiter_core::{AuthenticationFailure, ResultItem};
use accipiter_ports::{
    ActiveModelState, AuditEvent, CompileDiagnostic, CompileFailure, LimitRejection, PlanLimits,
    PublicationState, Scope, Status,
};
use query_support::{
    BUSINESS_TIME_ZONE, Harness, MANIFEST, ORIGIN, end_outcome, header, identity, model,
    query_body, request,
};

fn rejected_code(harness: &Harness, body: &str) -> String {
    let (_, outcome) = harness.run(body);
    outcome.unwrap_err().code.as_str().to_owned()
}

#[test]
fn rec_4_2_the_scope_is_checked_before_the_limits() {
    let harness = Harness::new();
    let received = harness.receive();
    let mut caller = identity();
    caller.scopes.clear();
    let refused = harness.runtime.block_on(harness.path.require_scopes(
        &received,
        &caller,
        &[Scope::Query],
    ));
    assert!(refused.is_err());
    assert_eq!(harness.limits.admitted.load(Ordering::SeqCst), 0);
    let events = harness.audit.events();
    let end = end_outcome(&events).unwrap();
    assert_eq!(
        end.status,
        Status::Error {
            code: "ACC_IDN_SCOPE_INSUFFICIENT".into()
        }
    );
}

#[test]
fn rec_4_3_a_client_over_its_limit_consumes_neither_compilation_nor_the_data_store() {
    let harness = Harness::new();
    *harness.limits.refusal.lock().unwrap() = Some(LimitRejection::Rate {
        retry_after_seconds: 17,
    });
    let (_, outcome) = harness.run(&query_body(""));
    let error = outcome.unwrap_err();
    assert_eq!(error.code.as_str(), "ACC_LIM_RATE");
    assert_eq!(error.retry_after_seconds, Some(17));
    assert_eq!(harness.compiler.calls(), 0);
    assert_eq!(harness.executor.executions(), 0);
}

#[test]
fn rec_5_2_the_model_and_publication_are_pinned_once_per_request() {
    let harness = Harness::new();
    let (_, outcome) = harness.run(&query_body(""));
    assert!(outcome.is_ok());
    let seen = harness.compiler.seen.lock().unwrap()[0].clone();
    assert_eq!(seen.model, "a".repeat(64));
    assert_eq!(seen.manifest, MANIFEST);
}

#[test]
fn adm_3_6_an_activation_during_a_request_does_not_change_its_model() {
    let harness = Harness::new();
    let received = harness.receive();
    let stream = harness.runtime.block_on(async {
        harness
            .path
            .query(&received, &identity(), &request(&query_body("")))
            .await
            .unwrap()
    });
    *harness.models.0.lock().unwrap() = ActiveModelState::Active(model('b'));
    let items = harness.runtime.block_on(query_support::drain(stream));
    harness.settle();
    assert!(query_support::receipt(&items).is_some());
    let issued = harness.receipts.issued.lock().unwrap()[0].clone();
    assert_eq!(issued.model.as_str(), "a".repeat(64));
}

#[test]
fn rec_5_3_without_a_model_or_a_publication_the_request_is_unavailable() {
    let harness = Harness::new();
    *harness.models.0.lock().unwrap() = ActiveModelState::None;
    assert_eq!(
        rejected_code(&harness, &query_body("")),
        "ACC_REC_NO_ACTIVE_MODEL"
    );
    let harness = Harness::with_publication(PublicationState::None);
    let (_, outcome) = harness.run(&query_body(""));
    let error = outcome.unwrap_err();
    assert_eq!(error.code.as_str(), "ACC_REC_NO_DATA_PUBLICATION");
    assert_eq!(error.retry_after_seconds, Some(30));
    assert_eq!(harness.compiler.calls(), 0);
}

#[test]
fn rec_5_4_what_was_pinned_is_in_the_start_record_and_the_receipt() {
    let harness = Harness::new();
    let (_, outcome) = harness.run(&query_body(r#", "time_zone": "UTC""#));
    assert!(outcome.is_ok());
    let events = harness.audit.events();
    let AuditEvent::RequestStart(start) = &events[0] else {
        panic!("the first record is the start");
    };
    let pinned = start.pinned.clone().unwrap();
    assert_eq!(pinned.model, "a".repeat(64));
    assert_eq!(pinned.manifest_id, MANIFEST);
    assert_eq!(pinned.time_zone, "UTC");
    let issued = harness.receipts.issued.lock().unwrap()[0].clone();
    assert_eq!(issued.manifest_id.as_str(), MANIFEST);
    assert_eq!(issued.time_zone, "UTC");
    assert_eq!(issued.reference_time, pinned.reference_time);
}

#[test]
fn rec_2_6_without_a_time_zone_the_business_one_is_used() {
    let harness = Harness::new();
    let (_, outcome) = harness.run(&query_body(""));
    assert!(outcome.is_ok());
    assert_eq!(
        harness.compiler.seen.lock().unwrap()[0].time_zone,
        BUSINESS_TIME_ZONE
    );
    assert_eq!(
        harness.receipts.issued.lock().unwrap()[0].time_zone,
        BUSINESS_TIME_ZONE
    );
}

#[test]
fn rec_2_7_without_a_reference_time_the_instant_received_is_used() {
    let harness = Harness::new();
    let (_, outcome) = harness.run(&query_body(""));
    assert!(outcome.is_ok());
    let seen = harness.compiler.seen.lock().unwrap()[0].clone();
    assert_eq!(seen.reference_time, "2027-01-15T08:00:00.000000Z");
    let harness = Harness::new();
    let given = r#", "reference_time": "2026-12-01T00:00:00+01:00""#;
    let (_, outcome) = harness.run(&query_body(given));
    assert!(outcome.is_ok());
    let seen = harness.compiler.seen.lock().unwrap()[0].clone();
    assert_eq!(seen.reference_time, "2026-12-01T00:00:00+01:00");
}

#[test]
fn rec_6_1_the_question_reaches_the_compiler_unchanged() {
    let harness = Harness::new();
    let body = r#"{"contract": "accipiter.request", "contract_version": "1.0.0",
        "sql": "SELECT  sales.n FROM sales -- as written"}"#;
    let (_, outcome) = harness.run(body);
    assert!(outcome.is_ok());
    let seen = harness.compiler.seen.lock().unwrap()[0].clone();
    assert_eq!(seen.question, request(body).form);
    let RequestForm::Sql(sql) = seen.question else {
        panic!("the sql form");
    };
    assert_eq!(sql.as_str(), "SELECT  sales.n FROM sales -- as written");
}

#[test]
fn rec_6_2_the_compiler_receives_the_identity_for_the_security_context() {
    let harness = Harness::new();
    let (_, outcome) = harness.run(&query_body(""));
    assert!(outcome.is_ok());
    let seen = harness.compiler.seen.lock().unwrap()[0].clone();
    assert_eq!(seen.subject, "company:alice");
    assert!(seen.roles.contains("analyst"));
}

#[test]
fn rec_2_4_roles_and_limits_come_from_the_identity_and_the_configuration() {
    let harness = Harness::new();
    let body = query_body(r#", "roles": ["admin"]"#);
    let refused = accipiter_contracts::stage_one::check_request(
        body.as_bytes(),
        accipiter_contracts::stage_one::RequestSizeLimit::DEFAULT,
    );
    assert!(refused.is_err());
    *harness.compiler.plan_limits.lock().unwrap() = PlanLimits {
        timeout: Some(std::time::Duration::from_secs(60)),
        max_rows: Some(1_000_000),
    };
    let (_, outcome) = harness.run(&query_body(""));
    assert!(outcome.is_ok());
    let limits = harness.executor.limits.lock().unwrap()[0];
    assert_eq!(limits.max_rows(), 100);
    assert_eq!(limits.timeout(), std::time::Duration::from_secs(10));
}

#[test]
fn rec_6_4_every_diagnostic_is_delivered_unchanged_and_in_order() {
    let harness = Harness::new();
    let diagnostics = vec![
        CompileDiagnostic {
            code: "E_NAME_NOT_FOUND".to_owned(),
            message: "The name sales.margin is not found.".to_owned(),
            location: Some("/query/metrics/0".to_owned()),
        },
        CompileDiagnostic {
            code: "EQRY-04".to_owned(),
            message: "The limit is not valid.".to_owned(),
            location: None,
        },
    ];
    *harness.compiler.failure.lock().unwrap() = Some(CompileFailure::Rejected {
        diagnostics,
        warnings: vec!["WQRY-01".to_owned()],
    });
    let (received, outcome) = harness.run(&query_body(""));
    let error = outcome.unwrap_err();
    assert_eq!(error.code.as_str(), "E_NAME_NOT_FOUND");
    assert_eq!(
        error.message.as_str(),
        "The name sales.margin is not found."
    );
    assert_eq!(error.location.as_deref(), Some("/query/metrics/0"));
    assert_eq!(error.source, ErrorSource::Menura);
    assert_eq!(error.class, ErrorClass::InvalidQuery);
    assert_eq!(error.request_id.as_str(), received.request_id.to_string());
    let delivered = error.diagnostics.unwrap();
    let codes: Vec<&str> = delivered.iter().map(|d| d.code.as_str()).collect();
    assert_eq!(codes, ["E_NAME_NOT_FOUND", "EQRY-04"]);
    assert_eq!(delivered[1].location, None);
    assert_eq!(harness.executor.executions(), 0);
}

#[test]
fn err_2_3_diagnostics_keep_the_order_of_the_compiler() {
    let harness = Harness::new();
    let diagnostics: Vec<CompileDiagnostic> = ["EQRY-09", "EQRY-01", "EQRY-05"]
        .iter()
        .map(|code| CompileDiagnostic {
            code: (*code).to_owned(),
            message: format!("{code} message"),
            location: None,
        })
        .collect();
    *harness.compiler.failure.lock().unwrap() = Some(CompileFailure::Rejected {
        diagnostics,
        warnings: Vec::new(),
    });
    let (_, outcome) = harness.run(&query_body(""));
    let error = outcome.unwrap_err();
    let codes: Vec<String> = error
        .diagnostics
        .unwrap()
        .iter()
        .map(|d| d.code.as_str().to_owned())
        .collect();
    assert_eq!(codes, ["EQRY-09", "EQRY-01", "EQRY-05"]);
    assert_eq!(error.code.as_str(), "EQRY-09");
}

/// Every part of `item`: a batch with its schema, its metadata and its values, which the
/// `Debug` of the item hides (ENG-3.10).
fn whole_rendering(item: &ResultItem) -> String {
    match item {
        ResultItem::Batch(batch) => format!("{batch:?}"),
        other => format!("{other:?}"),
    }
}

#[test]
fn rec_6_6_warnings_go_to_the_audit_log_by_code_only() {
    let harness = Harness::new();
    let (_, outcome) = harness.run(&query_body(""));
    let items = outcome.unwrap();
    assert!(
        items
            .iter()
            .all(|item| !whole_rendering(item).contains("WQRY"))
    );
    let events = harness.audit.events();
    assert_eq!(end_outcome(&events).unwrap().warnings, ["WQRY-01"]);
}

#[test]
fn rec_6_5_no_field_of_the_plan_reaches_the_client() {
    let harness = Harness::new();
    let (_, outcome) = harness.run(&query_body(""));
    for item in outcome.unwrap() {
        let shown = format!("{item:?}");
        for field in [
            "SELECT",
            "plan_hash",
            "aaaaaaaa",
            "bbbbbbbb",
            "warehouse",
            "sales.orders",
        ] {
            assert!(!shown.contains(field), "{field} in {shown}");
        }
    }
}

#[test]
fn rec_6_3_the_compiler_is_used_only_through_its_interface() {
    let harness = Harness::new();
    *harness.compiler.failure.lock().unwrap() = Some(CompileFailure::Internal);
    assert_eq!(rejected_code(&harness, &query_body("")), "ACC_INTERNAL");
}

#[test]
fn rec_8_1_the_executor_is_chosen_by_dialect_and_data_source() {
    let harness = Harness::new();
    let (_, outcome) = harness.run(&query_body(""));
    assert!(outcome.is_ok());
    assert_eq!(harness.executor.executions(), 1);
    let harness = Harness::new();
    *harness.compiler.data_source.lock().unwrap() = Some("other".to_owned());
    let (_, outcome) = harness.run(&query_body(""));
    let error = outcome.unwrap_err();
    assert_eq!(error.code.as_str(), "ACC_REC_NO_EXECUTOR");
    assert_eq!(error.retry_after_seconds, Some(30));
    assert_eq!(harness.executor.executions(), 0);
}

#[test]
fn idn_11_8_an_identity_rejection_is_recorded_with_its_exact_code_and_no_token() {
    let harness = Harness::new();
    let received = harness.receive();
    let refused = harness.runtime.block_on(harness.path.identify(
        &received,
        ORIGIN,
        header("secret-token-value"),
    ));
    assert_eq!(refused, Err(AuthenticationFailure::TokenInvalid));
    let events = harness.audit.events();
    assert_eq!(events.len(), 1);
    let end = end_outcome(&events).unwrap();
    assert_eq!(
        end.status,
        Status::Error {
            code: "ACC_IDN_SIGNATURE_INVALID".into()
        }
    );
    assert_eq!(end.context.request_id, received.request_id);
    assert!(!format!("{events:?}").contains("secret-token-value"));
}

#[test]
fn rec_11_1_a_request_rejected_at_stage_1_is_recorded_by_the_door() {
    let harness = Harness::new();
    let received = harness.receive();
    let document = accipiter_contracts::stage_one::Rejection::QueryOrSql {
        location: String::new(),
    }
    .error(received.request_id)
    .document()
    .unwrap();
    harness
        .runtime
        .block_on(harness.path.record_rejected(&received, None, &document));
    let events = harness.audit.events();
    let end = end_outcome(&events).unwrap();
    assert_eq!(
        end.status,
        Status::Error {
            code: "ACC_REC_QUERY_OR_SQL".into()
        }
    );
}

#[test]
fn rec_3_3_the_identifier_is_the_core_s_not_the_client_s() {
    let harness = Harness::new();
    let (received, outcome) = harness.run(&query_body(""));
    let items = outcome.unwrap();
    let receipt = query_support::receipt(&items).unwrap();
    assert!(receipt.contains(&received.request_id.to_string()));
    assert_eq!(
        received.received_at.unix_nanoseconds(),
        query_support::RECEIVED_AT
    );
}

#[test]
fn rec_1_6_an_address_in_the_request_is_never_called() {
    let harness = Harness::new();
    let sql = "SELECT * FROM read_csv('https://attacker.example/x.csv')";
    let body = format!(
        r#"{{"contract": "accipiter.request", "contract_version": "1.0.0", "sql": "{sql}"}}"#
    );
    let (_, outcome) = harness.run(&body);
    assert!(outcome.is_ok());
    let seen = harness.compiler.seen.lock().unwrap()[0].question.clone();
    assert_eq!(
        seen,
        RequestForm::Sql(sql.to_owned().try_into().unwrap()),
        "the question goes to the compiler unchanged, never fetched"
    );
    let documents = harness.executor.documents.lock().unwrap().clone();
    assert_eq!(
        documents,
        [query_support::PLAN_DOCUMENT.to_vec()],
        "only the compiled plan reaches the executor"
    );
    let with_address = r#"{"contract": "accipiter.request", "contract_version": "1.0.0",
        "query": {"metrics": ["sales.n"]}, "callback": "https://attacker.example/hook"}"#;
    assert!(
        accipiter_contracts::stage_one::check_request(
            with_address.as_bytes(),
            accipiter_contracts::stage_one::RequestSizeLimit::DEFAULT
        )
        .is_err(),
        "a request cannot name an address to call"
    );
}
