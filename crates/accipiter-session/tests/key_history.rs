//! The history of the ticket keys and their rotation (SES-2.9), with the test cases 24, 34, 35,
//! 41, 42 and 43 of `spec/behavior/session/tickets.md`. Keys are invented (TST-3.5).

#![cfg(test)]

mod common;

use accipiter_contracts::SessionTicket;
use accipiter_contracts::codes::{ErrorCode, TicketCause};
use accipiter_ports::{ObjectForm, ObjectKey, StoreError};
use accipiter_session::{IssueError, TicketRejection, session_form};
use common::*;
use serde_json::Value;

async fn check(replica: &Replica, ticket: &SessionTicket) -> Result<(), TicketRejection> {
    replica
        .validate(ticket, &issuer("corporate"), &subject("u-1842"))
        .await
        .map(|_| ())
}

fn record(seed: u8, signs_from: &str) -> String {
    format!(
        r#"{{"kid":"{}","signs_from":"{signs_from}","x":"{}"}}"#,
        kid_of(seed),
        x_of(seed)
    )
}

/// Keeps the list of `replicas` fresh while `seconds` pass.
async fn pass(
    clock: &std::sync::Arc<accipiter_ports::TestClock>,
    replicas: &[&Replica],
    seconds: u64,
) {
    for _ in 0..seconds / 5 {
        advance(clock, 5);
        for replica in replicas {
            replica.poll_if_due().await;
        }
    }
    advance(clock, seconds % 5);
}

#[tokio::test]
async fn ses_2_9_the_key_is_written_once_before_its_first_ticket_in_canonical_form() {
    let (durable, work, clock) = (Shared::default(), Shared::default(), clock());
    let replica = replica(&durable, &work, &clock, 1).await;
    assert_eq!(durable.0.keys(), Vec::<String>::new());
    advance(&clock, 3);
    replica.issue(&description(START)).await.unwrap();
    let object = format!("session-keys/{}.json", kid_of(1));
    let expected = record(1, "2026-11-28T12:00:03.000000Z");
    assert_eq!(durable.0.object(&object).unwrap(), expected.as_bytes());
    advance(&clock, 10);
    replica.issue(&description(START)).await.unwrap();
    let restarted = common::replica(&durable, &work, &clock, 1).await;
    restarted.issue(&description(START)).await.unwrap();
    assert_eq!(durable.0.object(&object).unwrap(), expected.as_bytes());
    assert_eq!(durable.0.keys(), [object]);
}

#[tokio::test]
async fn ses_2_9_an_existing_object_is_kept_as_it_is() {
    let (durable, work, clock) = (Shared::default(), Shared::default(), clock());
    let object = format!("session-keys/{}.json", kid_of(1));
    let earlier = record(1, "2026-11-01T00:00:00.000000Z");
    durable.0.put(&object, earlier.as_bytes());
    let replica = replica(&durable, &work, &clock, 1).await;
    let ticket = replica.issue(&description(START)).await.unwrap().ticket;
    assert_eq!(durable.0.object(&object).unwrap(), earlier.as_bytes());
    assert_eq!(check(&replica, &ticket).await, Ok(()));
}

#[tokio::test]
async fn ses_2_9_no_ticket_is_issued_before_its_key_is_in_the_history() {
    let (durable, work, clock) = (Shared::default(), Shared::default(), clock());
    let replica = replica(&durable, &work, &clock, 1).await;
    MemoryStore::set(&durable.0.writes_fail, true);
    let error = replica.issue(&description(START)).await.unwrap_err();
    assert_eq!(error, IssueError::KeyHistory(StoreError::Unavailable));
    assert_eq!(error.code(), ErrorCode::OpsStorageUnavailable);
    MemoryStore::set(&durable.0.writes_fail, false);
    assert!(replica.issue(&description(START)).await.is_ok());
}

#[tokio::test]
async fn ses_2_9a_case_24_case_34_case_43_a_retired_key_verifies_until_the_end_of_its_window() {
    let (durable, work, clock) = (Shared::default(), Shared::default(), clock());
    let old = replica(&durable, &work, &clock, 1).await;
    let ticket = old.issue(&description(START)).await.unwrap().ticket;
    advance(&clock, 3600);
    let new = replica(&durable, &work, &clock, 2).await;
    new.issue(&description(START + 3600)).await.unwrap();
    assert_eq!(check(&new, &ticket).await, Ok(()));
    let mut renewed_payload = parts(&ticket).1;
    let (header, _, _) = parts(&ticket);
    renewed_payload["exp"] = Value::from(START + 3600 + 3 * i64::from(MAX_DURATION));
    let late = forge(&header, &renewed_payload, 1);
    pass(&clock, &[&new], 2 * u64::from(MAX_DURATION) - 1).await;
    assert_eq!(check(&new, &late).await, Ok(()));
    advance(&clock, 1);
    new.poll().await;
    assert_eq!(
        check(&new, &late).await,
        Err(TicketRejection::Invalid(TicketCause::KeyUnknown))
    );
}

#[tokio::test]
async fn ses_2_9a_case_35_a_new_key_of_another_replica_is_read_once_and_accepted() {
    let (durable, work, clock) = (Shared::default(), Shared::default(), clock());
    let first = replica(&durable, &work, &clock, 1).await;
    let second = replica(&durable, &work, &clock, 2).await;
    let ticket = second.issue(&description(START)).await.unwrap().ticket;
    assert_eq!(check(&first, &ticket).await, Ok(()));
}

#[tokio::test]
async fn ses_2_9a_case_41_an_unknown_kid_while_the_durable_place_is_unreachable() {
    let (durable, work, clock) = (Shared::default(), Shared::default(), clock());
    let first = replica(&durable, &work, &clock, 1).await;
    let second = replica(&durable, &work, &clock, 2).await;
    let ticket = second.issue(&description(START)).await.unwrap().ticket;
    MemoryStore::set(&durable.0.reads_fail, true);
    let rejection = check(&first, &ticket).await.unwrap_err();
    assert_eq!(rejection, TicketRejection::Storage(StoreError::Unavailable));
    assert_eq!(rejection.code(), ErrorCode::OpsStorageUnavailable);
    MemoryStore::set(&durable.0.reads_fail, false);
    assert_eq!(check(&first, &ticket).await, Ok(()));
}

#[tokio::test]
async fn ses_2_9b_case_42_an_invalid_record_is_ignored() {
    let (durable, work, clock) = (Shared::default(), Shared::default(), clock());
    let object = format!("session-keys/{}.json", kid_of(3));
    let wrong = format!(
        r#"{{"kid":"{}","signs_from":"2026-11-01T00:00:00.000000Z","x":"{}"}}"#,
        kid_of(3),
        x_of(4)
    );
    durable.0.put(&object, wrong.as_bytes());
    durable.0.put("session-keys/garbage.json", b"not json");
    let replica = replica(&durable, &work, &clock, 1).await;
    let ticket = replica.issue(&description(START)).await.unwrap().ticket;
    let (mut header, payload, _) = parts(&ticket);
    header["kid"] = Value::from(kid_of(3));
    let forged = forge(&header, &payload, 3);
    assert_eq!(
        check(&replica, &forged).await,
        Err(TicketRejection::Invalid(TicketCause::KeyUnknown))
    );
    let not_canonical = format!(
        r#"{{"x":"{}","kid":"{}","signs_from":"2026-11-01T00:00:00.000000Z"}}"#,
        x_of(3),
        kid_of(3)
    );
    durable.0.put(&object, not_canonical.as_bytes());
    assert_eq!(
        check(&replica, &forged).await,
        Err(TicketRejection::Invalid(TicketCause::KeyUnknown))
    );
    durable
        .0
        .put(&object, record(3, "2026-11-01T00:00:00.000000Z").as_bytes());
    let fresh = common::replica(&durable, &work, &clock, 1).await;
    assert_eq!(check(&fresh, &forged).await, Ok(()));
}

#[tokio::test]
async fn ses_2_9a_the_history_is_read_again_at_each_poll() {
    let (durable, work, clock) = (Shared::default(), Shared::default(), clock());
    let first = replica(&durable, &work, &clock, 1).await;
    let second = replica(&durable, &work, &clock, 2).await;
    let ticket = second.issue(&description(START)).await.unwrap().ticket;
    advance(&clock, 5);
    assert!(first.poll_if_due().await);
    MemoryStore::set(&durable.0.reads_fail, true);
    assert_eq!(check(&first, &ticket).await, Ok(()));
}

#[tokio::test]
async fn adm_10_9_a_key_of_the_history_has_its_form_and_a_changed_one_has_not() {
    let (durable, work, clock) = (Shared::default(), Shared::default(), clock());
    let replica = replica(&durable, &work, &clock, 1).await;
    replica.issue(&description(START)).await.unwrap();
    let object = format!("session-keys/{}.json", kid_of(1));
    let content = durable.0.object(&object).unwrap();
    let key = ObjectKey::new(&object).unwrap();
    assert_eq!(session_form(&key, &content), ObjectForm::Valid);
    assert_eq!(session_form(&key, b"{}"), ObjectForm::Invalid);
    let renamed = ObjectKey::new("session-keys/other.json").unwrap();
    assert_eq!(session_form(&renamed, &content), ObjectForm::Invalid);
    let other = ObjectKey::new("receipt-keys/other.json").unwrap();
    assert_eq!(session_form(&other, &content), ObjectForm::Undefined);
}
