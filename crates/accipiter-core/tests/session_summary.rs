//! The summary of a session through the core (RCP-6.8, RCP-6.8a): the requests of the session
//! from the audit log, the caller's kept receipts of them, the summary signed by the receipt
//! component, and the one end record of the request (AUD-2.5).

#![cfg(test)]

mod query_support;

use accipiter_contracts::common::Door;
use accipiter_contracts::{RequestId, SessionTicket, SignedReceipt};
use accipiter_core::{SessionReceived, Subject};
use accipiter_ports::{
    AuditEvent, ReceiptOwner, SessionOperation, SessionReply, SessionSummaryFacts, Status,
};
use query_support::*;

const SUMMARY: &str = "sessionSummary";

fn receive(harness: &Harness) -> SessionReceived {
    let request_id = harness.path.first_stages().start().unwrap();
    harness
        .path
        .received_session(request_id, Door::Api, SUMMARY)
}

fn accept_summary(harness: &Harness) {
    let mut answer = harness.sessions.answer.lock().unwrap();
    if let Ok(accepted) = answer.as_mut() {
        accepted.reply = SessionReply::SummaryAccepted;
        accepted.record.presented = None;
    }
}

fn summarize(harness: &Harness, received: &SessionReceived) -> Result<SessionReply, String> {
    let ticket = SessionTicket::try_from("presented-ticket".to_owned()).unwrap();
    harness
        .runtime
        .block_on(harness.path.session(
            received,
            &identity(),
            &SessionOperation::Summary,
            Some(&ticket),
        ))
        .map_err(|document| document.code.as_str().to_owned())
}

fn receipt(text: &str) -> SignedReceipt {
    SignedReceipt::try_from(text.to_owned()).unwrap()
}

fn request(harness: &Harness) -> RequestId {
    harness.receive().request_id
}

fn end_statuses(harness: &Harness) -> Vec<Status> {
    harness
        .audit
        .events()
        .into_iter()
        .filter_map(|event| match event {
            AuditEvent::SessionEnd(end) => Some(end.status),
            _ => None,
        })
        .collect()
}

#[test]
fn rcp_6_8a_the_summary_covers_the_callers_kept_receipts_of_the_session() {
    let harness = Harness::new();
    accept_summary(&harness);
    let (own, other, without) = (request(&harness), request(&harness), request(&harness));
    let owner = ReceiptOwner::of(&identity());
    let mut someone = identity();
    someone.subject = Subject::new("bob".to_owned()).unwrap();
    {
        let mut kept = harness.kept.kept.lock().unwrap();
        kept.push((own, owner, receipt("own.receipt.jws")));
        kept.push((
            other,
            ReceiptOwner::of(&someone),
            receipt("other.receipt.jws"),
        ));
    }
    *harness.reader.session_requests.lock().unwrap() = Some(vec![own, other, without]);
    let received = receive(&harness);
    let reply = summarize(&harness, &received).unwrap();
    assert_eq!(
        reply,
        SessionReply::Summary(
            format!("summary.{SESSION_ID}.own.receipt.jws")
                .try_into()
                .unwrap()
        )
    );
    let reads = harness.reader.reads();
    assert_eq!(
        reads
            .iter()
            .map(|(asked, _)| asked.clone())
            .collect::<Vec<_>>(),
        [Asked::Session {
            session_id: SESSION_ID.to_owned(),
            issuer_id: "company".to_owned(),
            subject: "alice".to_owned(),
        }]
    );
    let summarized: Vec<SessionSummaryFacts> = harness.receipts.summarized.lock().unwrap().clone();
    assert_eq!(summarized.len(), 1);
    assert_eq!(summarized[0].session_id.as_str(), SESSION_ID);
    assert_eq!(summarized[0].pinned.manifest_id, MANIFEST);
    assert_eq!(summarized[0].receipts, [receipt("own.receipt.jws")]);
    assert_eq!(end_statuses(&harness), [Status::Ok]);
}

#[test]
fn rcp_6_8a_a_session_without_receipts_gives_an_empty_summary() {
    let harness = Harness::new();
    accept_summary(&harness);
    let received = receive(&harness);
    let reply = summarize(&harness, &received).unwrap();
    assert_eq!(
        reply,
        SessionReply::Summary(format!("summary.{SESSION_ID}.").try_into().unwrap())
    );
}

#[test]
fn rcp_6_8a_an_unreadable_audit_log_or_key_fails_and_is_recorded() {
    let harness = Harness::new();
    accept_summary(&harness);
    *harness.reader.session_requests.lock().unwrap() = None;
    let received = receive(&harness);
    assert_eq!(
        summarize(&harness, &received),
        Err("ACC_AUD_UNAVAILABLE".to_owned())
    );
    *harness.reader.session_requests.lock().unwrap() = Some(Vec::new());
    harness
        .receipts
        .key_unavailable
        .store(true, std::sync::atomic::Ordering::SeqCst);
    let received = receive(&harness);
    assert_eq!(
        summarize(&harness, &received),
        Err("ACC_RCP_SIGNING_UNAVAILABLE".to_owned())
    );
    let codes: Vec<String> = end_statuses(&harness)
        .into_iter()
        .map(|status| match status {
            Status::Error { code } => code.into_owned(),
            other => format!("{other:?}"),
        })
        .collect();
    assert_eq!(
        codes,
        ["ACC_AUD_UNAVAILABLE", "ACC_RCP_SIGNING_UNAVAILABLE"]
    );
}
