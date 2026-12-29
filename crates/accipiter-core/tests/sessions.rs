//! The session routes through the core: identity, scope, the session component and the one end
//! record of each request (SES-3.1, SES-2.6, AUD-2.2, AUD-2.5).

#![cfg(test)]

mod query_support;

use std::collections::BTreeSet;
use std::sync::atomic::Ordering;

use accipiter_contracts::SessionTicket;
use accipiter_contracts::codes::ErrorCode;
use accipiter_contracts::common::Door;
use accipiter_contracts::documents::audit_record::Purpose;
use accipiter_contracts::documents::session::RenewSessionBody;
use accipiter_core::SessionReceived;
use accipiter_ports::{AuditEvent, Scope, SessionEnd, SessionOperation, SessionReply, Status};
use query_support::*;

const RENEW: &str = "renewSession";

fn receive(harness: &Harness) -> SessionReceived {
    let request_id = harness.path.first_stages().start().unwrap();
    harness.path.received_session(request_id, Door::Api, RENEW)
}

fn ends(harness: &Harness) -> Vec<SessionEnd> {
    harness
        .audit
        .events()
        .into_iter()
        .filter_map(|event| match event {
            AuditEvent::SessionEnd(end) => Some(end),
            _ => None,
        })
        .collect()
}

fn ticket() -> SessionTicket {
    SessionTicket::try_from("presented-ticket".to_owned()).unwrap()
}

fn renew(harness: &Harness, received: &SessionReceived) -> Result<SessionReply, String> {
    let operation = SessionOperation::Renew(RenewSessionBody::default());
    harness
        .runtime
        .block_on(
            harness
                .path
                .session(received, &identity(), &operation, Some(&ticket())),
        )
        .map_err(|document| document.code.as_str().to_owned())
}

#[test]
fn aud_2_5_an_answer_has_one_end_record_with_its_action_session_pin_and_target() {
    let harness = Harness::new();
    let received = receive(&harness);
    let reply = renew(&harness, &received).unwrap();
    assert!(matches!(reply, SessionReply::News(_)));
    let calls = harness.sessions.calls.lock().unwrap().clone();
    assert_eq!(calls.len(), 1);
    assert_eq!(calls[0].1.as_deref(), Some("presented-ticket"));
    let ends = ends(&harness);
    assert_eq!(ends.len(), 1);
    let end = &ends[0];
    assert_eq!(end.action, RENEW);
    assert_eq!(end.status, Status::Ok);
    assert_eq!(end.context.purpose, Purpose::Query);
    assert_eq!(end.context.request_id, received.request_id());
    assert_eq!(
        end.context
            .session_id
            .as_ref()
            .map(accipiter_contracts::Uuid::as_str),
        Some(SESSION_ID)
    );
    assert_eq!(end.target.as_deref(), Some(PRESENTED_ID));
    assert_eq!(end.pinned.as_ref().unwrap().manifest_id, MANIFEST);
    assert!(end.context.identity.is_some());
    assert!(!format!("{:?}", harness.audit.events()).contains("presented-ticket"));
}

#[test]
fn ses_2_6_an_invalid_ticket_answers_invalid_and_records_its_exact_cause() {
    let harness = Harness::new();
    harness
        .sessions
        .refuse(ErrorCode::SesTicketInvalid, "ACC_SES_TICKET_SIGNATURE");
    let received = receive(&harness);
    assert_eq!(
        renew(&harness, &received),
        Err("ACC_SES_TICKET_INVALID".to_owned())
    );
    let ends = ends(&harness);
    assert_eq!(ends.len(), 1);
    assert_eq!(
        ends[0].status,
        Status::Error {
            code: "ACC_SES_TICKET_SIGNATURE".into()
        }
    );
    assert_eq!(ends[0].action, RENEW);
    assert!(ends[0].context.session_id.is_none());
    assert!(ends[0].pinned.is_none());
}

#[test]
fn aud_2_5_an_answer_whose_record_is_not_confirmed_is_unavailable() {
    let harness = Harness::new();
    harness.audit.unavailable.store(true, Ordering::SeqCst);
    let received = receive(&harness);
    assert_eq!(
        renew(&harness, &received),
        Err("ACC_AUD_UNAVAILABLE".to_owned())
    );
}

#[test]
fn aud_2_2_an_invalid_token_on_a_session_route_records_its_exact_code_and_action() {
    let harness = Harness::new();
    let received = receive(&harness);
    let identified = harness.runtime.block_on(harness.path.identify_session(
        &received,
        ORIGIN,
        header("forged"),
    ));
    assert!(identified.is_err());
    let ends = ends(&harness);
    assert_eq!(ends.len(), 1);
    assert_eq!(ends[0].action, RENEW);
    assert_eq!(
        ends[0].status,
        Status::Error {
            code: "ACC_IDN_SIGNATURE_INVALID".into()
        }
    );
    assert!(ends[0].context.identity.is_none());
    assert!(ends[0].timings_ms.contains_key("identify"));
}

#[test]
fn ses_3_1_a_session_route_accepts_query_or_discover() {
    let harness = Harness::new();
    let scopes = [Scope::Query, Scope::Discover];
    let check = |held: &[Scope]| {
        let caller = accipiter_ports::Identity {
            scopes: held.iter().copied().collect::<BTreeSet<_>>(),
            ..identity()
        };
        let received = receive(&harness);
        harness.runtime.block_on(
            harness
                .path
                .require_session_scopes(&received, &caller, &scopes),
        )
    };
    assert!(check(&[Scope::Query]).is_ok());
    assert!(check(&[Scope::Discover]).is_ok());
    assert_eq!(ends(&harness).len(), 0);
    assert!(check(&[Scope::Admin]).is_err());
    let ends = ends(&harness);
    assert_eq!(ends.len(), 1);
    assert_eq!(
        ends[0].status,
        Status::Error {
            code: "ACC_IDN_SCOPE_INSUFFICIENT".into()
        }
    );
}

/// The answer to a request for the session of the ticket and its news.
fn described(harness: &Harness, received: &SessionReceived) -> String {
    let (caller, ticket) = (identity(), ticket());
    let answer = harness.path.session_with_news(received, &caller, &ticket);
    let refused = harness.runtime.block_on(answer).unwrap_err();
    refused.code.as_str().to_owned()
}

#[test]
fn mcp_3_8_a_session_with_its_news_that_is_refused_has_one_end_record() {
    let harness = Harness::new();
    let refused = ErrorCode::SesTicketInvalid;
    harness.sessions.refuse(refused, "ACC_SES_TICKET_CLOSED");
    let request_id = harness.path.first_stages().start().unwrap();
    let identified = harness
        .path
        .received(request_id, Door::Mcp, Purpose::Discover);
    let received = identified.to_session("describeSession");
    assert_eq!(described(&harness, &received), refused.text());
    assert_eq!(harness.sessions.calls.lock().unwrap().len(), 1);
    let ends = ends(&harness);
    assert_eq!(ends.len(), 1);
    assert_eq!(ends[0].action, "describeSession");
    assert_eq!(ends[0].context.purpose, Purpose::Query);
    assert_eq!(ends[0].context.door, Door::Mcp);
    let code = "ACC_SES_TICKET_CLOSED".into();
    assert_eq!(ends[0].status, Status::Error { code });
}

#[test]
fn mcp_3_8_a_session_component_that_answers_something_else_is_an_internal_failure() {
    // The component of the test answers news to both functions.
    let harness = Harness::new();
    let received = receive(&harness);
    assert_eq!(described(&harness, &received), "ACC_INTERNAL");
    assert_eq!(ends(&harness).len(), 1);
}
