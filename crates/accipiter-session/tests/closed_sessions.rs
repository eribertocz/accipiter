//! Closing sessions and the list of closed sessions (SES-7.2, SES-7.3, OPS-2.5, OPS-3.3), with
//! the test cases 11, 12, 40, 43 and 44 of `spec/behavior/session/tickets.md`. Values are
//! invented (TST-3.5).

#![cfg(test)]

mod common;

use accipiter_contracts::SessionTicket;
use accipiter_contracts::codes::{ErrorCode, TicketCause};
use accipiter_ports::StoreError;
use accipiter_session::{TicketClaims, TicketRejection};
use common::*;

const CLOSED: TicketRejection = TicketRejection::Invalid(TicketCause::Closed);

async fn check(replica: &Replica, ticket: &SessionTicket) -> Result<TicketClaims, TicketRejection> {
    replica
        .validate(ticket, &issuer("corporate"), &subject("u-1842"))
        .await
}

fn object_of(claims: &TicketClaims) -> String {
    format!("closed-sessions/{}.json", claims.session_id.as_str())
}

#[tokio::test]
async fn ses_7_2_ops_3_3_case_11_closed_at_once_here_and_after_the_next_poll_elsewhere() {
    let (durable, work, clock) = (Shared::default(), Shared::default(), clock());
    let first = replica(&durable, &work, &clock, 1).await;
    let second = replica(&durable, &work, &clock, 1).await;
    let ticket = first.issue(&description(START)).await.unwrap().ticket;
    let claims = check(&first, &ticket).await.unwrap();
    first.close(&claims).await.unwrap();
    assert_eq!(check(&first, &ticket).await, Err(CLOSED));
    assert_eq!(check(&second, &ticket).await.map(|_| ()), Ok(()));
    advance(&clock, 4);
    assert!(!second.poll_if_due().await);
    assert!(check(&second, &ticket).await.is_ok());
    advance(&clock, 1);
    assert!(second.poll_if_due().await);
    let rejection = check(&second, &ticket).await.unwrap_err();
    assert_eq!(rejection, CLOSED);
    assert_eq!(rejection.code(), ErrorCode::SesTicketInvalid);
}

#[tokio::test]
async fn ops_3_3_a_close_reaches_every_replica_within_one_poll_and_a_stale_list_refuses() {
    let (durable, work, clock) = (Shared::default(), Shared::default(), clock());
    let first = replica(&durable, &work, &clock, 1).await;
    let second = replica(&durable, &work, &clock, 1).await;
    let ticket = first.issue(&description(START)).await.unwrap().ticket;
    let claims = check(&first, &ticket).await.unwrap();
    first.close(&claims).await.unwrap();
    assert_eq!(check(&first, &ticket).await, Err(CLOSED), "at once here");
    for second_of_poll in 1..=4 {
        advance(&clock, 1);
        assert!(!second.poll_if_due().await, "{second_of_poll} s");
        assert!(
            check(&second, &ticket).await.is_ok(),
            "it may keep working up to 5 s elsewhere"
        );
    }
    advance(&clock, 1);
    assert!(second.poll_if_due().await, "every 5 seconds");
    assert_eq!(check(&second, &ticket).await, Err(CLOSED), "within 5 s");
    let open = first.issue(&description(START)).await.unwrap().ticket;
    MemoryStore::set(&work.0.lists_fail, true);
    for _ in 0..11 {
        advance(&clock, 5);
        second.poll_if_due().await;
    }
    assert!(check(&second, &open).await.is_ok(), "55 s without a list");
    advance(&clock, 6);
    second.poll_if_due().await;
    assert_eq!(
        check(&second, &open).await,
        Err(TicketRejection::Unavailable),
        "after 60 s, SES-7.3 applies"
    );
}

#[tokio::test]
async fn ses_7_2_the_object_is_the_canonical_document_written_only_if_absent() {
    let (durable, work, clock) = (Shared::default(), Shared::default(), clock());
    let replica = replica(&durable, &work, &clock, 1).await;
    let ticket = replica.issue(&description(START)).await.unwrap().ticket;
    let claims = check(&replica, &ticket).await.unwrap();
    replica.close(&claims).await.unwrap();
    let id = claims.session_id.as_str();
    let expected = format!(r#"{{"expires_at":"2026-11-28T20:00:00.000000Z","session_id":"{id}"}}"#);
    assert_eq!(
        work.0.object(&object_of(&claims)).unwrap(),
        expected.as_bytes()
    );
    work.0.put(&object_of(&claims), b"kept");
    let again = common::replica(&durable, &work, &clock, 1).await;
    assert_eq!(again.close(&claims).await, Ok(()));
    assert_eq!(work.0.object(&object_of(&claims)).unwrap(), b"kept");
    assert!(
        durable
            .0
            .keys()
            .iter()
            .all(|key| key.starts_with("session-keys/"))
    );
}

#[tokio::test]
async fn ses_7_2_a_close_that_can_neither_write_nor_read_fails_and_closes_nothing() {
    let (durable, work, clock) = (Shared::default(), Shared::default(), clock());
    let replica = replica(&durable, &work, &clock, 1).await;
    let ticket = replica.issue(&description(START)).await.unwrap().ticket;
    let claims = check(&replica, &ticket).await.unwrap();
    MemoryStore::set(&work.0.writes_fail, true);
    MemoryStore::set(&work.0.reads_fail, true);
    let error = replica.close(&claims).await.unwrap_err();
    assert_eq!(error, StoreError::Unavailable);
    assert_eq!(error.code(), ErrorCode::OpsStorageUnavailable);
    assert!(check(&replica, &ticket).await.is_ok());
    MemoryStore::set(&work.0.reads_fail, false);
    work.0
        .put(&object_of(&claims), b"written by another replica");
    assert_eq!(replica.close(&claims).await, Ok(()));
    assert_eq!(check(&replica, &ticket).await, Err(CLOSED));
}

#[tokio::test]
async fn ses_7_3_case_12_case_40_a_stale_list_refuses_every_ticket() {
    let (durable, work, clock) = (Shared::default(), Shared::default(), clock());
    let replica = replica(&durable, &work, &clock, 1).await;
    let ticket = replica.issue(&description(START)).await.unwrap().ticket;
    MemoryStore::set(&work.0.lists_fail, true);
    for _ in 0..12 {
        advance(&clock, 5);
        replica.poll_if_due().await;
    }
    advance(&clock, 1);
    let rejection = check(&replica, &ticket).await.unwrap_err();
    assert_eq!(rejection, TicketRejection::Unavailable);
    assert_eq!(rejection.code(), ErrorCode::SesUnavailable);
    let malformed = SessionTicket::try_from("not-a-ticket".to_owned()).unwrap();
    assert_eq!(
        check(&replica, &malformed).await,
        Err(TicketRejection::Unavailable)
    );
    MemoryStore::set(&work.0.lists_fail, false);
    advance(&clock, 5);
    replica.poll_if_due().await;
    assert!(check(&replica, &ticket).await.is_ok());
}

#[tokio::test]
async fn ses_7_3_a_replica_that_never_read_the_list_accepts_no_ticket() {
    let (durable, work, clock) = (Shared::default(), Shared::default(), clock());
    let issuing = replica(&durable, &work, &clock, 1).await;
    let ticket = issuing.issue(&description(START)).await.unwrap().ticket;
    MemoryStore::set(&work.0.lists_fail, true);
    let blind = replica(&durable, &work, &clock, 1).await;
    assert_eq!(
        check(&blind, &ticket).await,
        Err(TicketRejection::Unavailable)
    );
}

#[tokio::test]
async fn ops_2_5_ses_7_2_case_43_an_expired_document_is_ignored_and_deleted_at_its_instant() {
    let (durable, work, clock) = (Shared::default(), Shared::default(), clock());
    let replica = replica(&durable, &work, &clock, 1).await;
    let id = "0193a1b0-1111-7222-8333-444455556666";
    let key = format!("closed-sessions/{id}.json");
    let document = format!(r#"{{"expires_at":"2026-11-28T12:00:10.000000Z","session_id":"{id}"}}"#);
    work.0.put(&key, document.as_bytes());
    advance(&clock, 5);
    replica.poll_if_due().await;
    assert!(work.0.object(&key).is_some());
    advance(&clock, 5);
    MemoryStore::set(&work.0.deletes_fail, true);
    replica.poll_if_due().await;
    assert!(work.0.object(&key).is_some());
    MemoryStore::set(&work.0.deletes_fail, false);
    advance(&clock, 5);
    replica.poll_if_due().await;
    assert_eq!(work.0.object(&key), None);
    assert_eq!(*work.0.deleted.lock().unwrap(), [key]);
}

#[tokio::test]
async fn ses_7_2_ses_7_3_case_44_unreadable_and_foreign_objects_count_as_closed_and_stay() {
    let (durable, work, clock) = (Shared::default(), Shared::default(), clock());
    let replica = replica(&durable, &work, &clock, 1).await;
    let first = replica.issue(&description(START)).await.unwrap();
    let second = replica.issue(&description(START)).await.unwrap();
    let unreadable = object_of(&first.claims);
    let foreign = object_of(&second.claims);
    work.0.put(&unreadable, b"{}");
    work.0.make_unreadable(&unreadable);
    let past = format!(
        r#"{{"expires_at":"2026-11-28T12:00:00Z","session_id":"{}"}}"#,
        second.claims.session_id.as_str()
    );
    work.0.put(&foreign, past.as_bytes());
    for _ in 0..13 {
        advance(&clock, 5);
        replica.poll_if_due().await;
    }
    assert_eq!(check(&replica, &first.ticket).await, Err(CLOSED));
    assert_eq!(check(&replica, &second.ticket).await, Err(CLOSED));
    assert!(work.0.object(&unreadable).is_some());
    assert!(work.0.object(&foreign).is_some());
    assert!(work.0.deleted.lock().unwrap().is_empty());
}
