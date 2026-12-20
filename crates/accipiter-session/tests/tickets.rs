//! Issuing and validating session tickets (SES-2, SES-7.1), with the test cases of
//! `spec/behavior/session/tickets.md`. Keys, owners and values are invented (TST-3.5).

#![cfg(test)]

mod common;

use std::collections::BTreeSet;

use accipiter_contracts::codes::{ErrorCode, TicketCause};
use accipiter_contracts::{RequestId, SessionTicket};
use accipiter_ports::StoreError;
use accipiter_session::{IssueError, SessionKind, TicketRejection};
use common::*;
use serde_json::{Value, json};

fn invalid(cause: TicketCause) -> TicketRejection {
    TicketRejection::Invalid(cause)
}

async fn check(replica: &Replica, ticket: &SessionTicket) -> Result<(), TicketRejection> {
    replica
        .validate(ticket, &issuer("corporate"), &subject("u-1842"))
        .await
        .map(|_| ())
}

#[tokio::test]
async fn ses_2_1_ses_2_2_ses_2_10_the_ticket_has_exactly_the_members_of_the_contract() {
    let (durable, work, clock) = (Shared::default(), Shared::default(), clock());
    let replica = replica(&durable, &work, &clock, 1).await;
    let issued = replica.issue(&description(START)).await.unwrap();
    let (header, payload, _) = parts(&issued.ticket);
    assert_eq!(
        header,
        json!({"alg": "EdDSA", "kid": kid_of(1), "typ": "accipiter-session+jwt"})
    );
    let names: BTreeSet<&str> = payload
        .as_object()
        .unwrap()
        .keys()
        .map(String::as_str)
        .collect();
    let expected = [
        "env",
        "exp",
        "iat",
        "iss",
        "issuer_id",
        "jti",
        "kind",
        "manifest",
        "model",
        "ref",
        "short",
        "sub",
        "tz",
    ];
    assert_eq!(names, expected.into_iter().collect());
    assert_eq!(payload["iss"], "https://accipiter.company.example");
    assert_eq!(payload["env"], "prod");
    assert_eq!(payload["iat"], START);
    assert_eq!(payload["exp"], START + EIGHT_HOURS);
    assert_eq!(payload["ref"], "2026-11-28T08:00:00.000000-04:00");
    assert_eq!(payload["kind"], "current");
    assert_eq!(payload["short"], false);
    let jti = payload["jti"].as_str().unwrap();
    assert_eq!(jti, issued.claims.session_id.as_str());
    let identifier = RequestId::parse(jti).unwrap();
    assert_eq!(
        identifier.unix_milliseconds(),
        u64::try_from(START).unwrap() * 1000
    );
    let segments: Vec<&str> = issued.ticket.as_str().split('.').collect();
    let canonical = accipiter_contracts::canonical::canonical_json(&payload).unwrap();
    assert_eq!(decode(segments[1]), canonical.into_bytes());
    assert_eq!(decode(segments[2]).len(), 64);
    let validated = check(&replica, &issued.ticket).await;
    assert_eq!(validated, Ok(()));
}

#[tokio::test]
async fn ses_2_1_the_same_clock_and_randomness_give_the_same_ticket() {
    let mut tickets = Vec::new();
    for _ in 0..2 {
        let (durable, work, clock) = (Shared::default(), Shared::default(), clock());
        let replica = replica(&durable, &work, &clock, 1).await;
        tickets.push(replica.issue(&description(START)).await.unwrap().ticket);
    }
    assert_eq!(tickets[0].as_str(), tickets[1].as_str());
}

#[tokio::test]
async fn ses_2_1_a_description_whose_expiry_is_not_after_its_issue_is_refused() {
    let (durable, work, clock) = (Shared::default(), Shared::default(), clock());
    let replica = replica(&durable, &work, &clock, 1).await;
    let mut wrong = description(START);
    wrong.expires_at = START;
    let error = replica.issue(&wrong).await.unwrap_err();
    assert_eq!(error, IssueError::Description);
    assert_eq!(error.code(), ErrorCode::Internal);
}

#[tokio::test]
async fn ses_2_4_case_4_a_ticket_altered_by_one_character_is_invalid() {
    let (durable, work, clock) = (Shared::default(), Shared::default(), clock());
    let replica = replica(&durable, &work, &clock, 1).await;
    let ticket = replica.issue(&description(START)).await.unwrap().ticket;
    let text = ticket.as_str();
    let mut causes = BTreeSet::new();
    for index in [5, text.find('.').unwrap() + 7, text.len() - 10] {
        let mut bytes = text.as_bytes().to_vec();
        bytes[index] = if bytes[index] == b'A' { b'B' } else { b'A' };
        let altered = SessionTicket::try_from(String::from_utf8(bytes).unwrap()).unwrap();
        let rejection = check(&replica, &altered).await.unwrap_err();
        assert_eq!(rejection.code(), ErrorCode::SesTicketInvalid);
        causes.insert(rejection.cause().unwrap());
    }
    assert!(causes.contains(&TicketCause::Signature));
}

#[tokio::test]
async fn ses_2_5_ses_2_6_case_5_a_ticket_of_another_user_is_invalid_like_case_4() {
    let (durable, work, clock) = (Shared::default(), Shared::default(), clock());
    let replica = replica(&durable, &work, &clock, 1).await;
    let ticket = replica.issue(&description(START)).await.unwrap().ticket;
    let rejection = replica
        .validate(&ticket, &issuer("corporate"), &subject("u-9999"))
        .await
        .unwrap_err();
    assert_eq!(rejection, invalid(TicketCause::Owner));
    assert_eq!(rejection.code(), ErrorCode::SesTicketInvalid);
    let rejection = replica
        .validate(&ticket, &issuer("partner"), &subject("u-1842"))
        .await
        .unwrap_err();
    assert_eq!(rejection, invalid(TicketCause::Owner));
}

#[tokio::test]
async fn ses_2_5_case_33_issuer_and_subject_are_two_strings_never_joined() {
    let (durable, work, clock) = (Shared::default(), Shared::default(), clock());
    let replica = replica(&durable, &work, &clock, 1).await;
    let issued = replica
        .issue(&description_of("a", "b:c", START))
        .await
        .unwrap();
    let rejection = replica
        .validate(&issued.ticket, &issuer("a:b"), &subject("c"))
        .await
        .unwrap_err();
    assert_eq!(rejection, invalid(TicketCause::Owner));
    let accepted = replica
        .validate(&issued.ticket, &issuer("a"), &subject("b:c"))
        .await;
    assert_eq!(accepted.unwrap().subject, "b:c");
}

#[tokio::test]
async fn ses_2_3_case_6_a_ticket_signed_with_another_key_is_rejected() {
    let (durable, work, clock) = (Shared::default(), Shared::default(), clock());
    let replica = replica(&durable, &work, &clock, 1).await;
    let ticket = replica.issue(&description(START)).await.unwrap().ticket;
    let (header, payload, _) = parts(&ticket);
    let receipt_key = 9;
    let own_kid = forge(&header, &payload, receipt_key);
    assert_eq!(
        check(&replica, &own_kid).await,
        Err(invalid(TicketCause::Signature))
    );
    let mut other = header.clone();
    other["kid"] = Value::from(kid_of(receipt_key));
    let other_kid = forge(&other, &payload, receipt_key);
    assert_eq!(
        check(&replica, &other_kid).await,
        Err(invalid(TicketCause::KeyUnknown))
    );
}

#[tokio::test]
async fn ses_2_4_case_7_a_ticket_with_alg_none_is_rejected() {
    let (durable, work, clock) = (Shared::default(), Shared::default(), clock());
    let replica = replica(&durable, &work, &clock, 1).await;
    let ticket = replica.issue(&description(START)).await.unwrap().ticket;
    let (mut header, payload, _) = parts(&ticket);
    header["alg"] = Value::from("none");
    let forged = forge(&header, &payload, 1);
    assert_eq!(
        check(&replica, &forged).await,
        Err(invalid(TicketCause::Algorithm))
    );
    let unsigned: String = forged.as_str().rsplit_once('.').unwrap().0.to_owned() + ".";
    let unsigned = SessionTicket::try_from(unsigned).unwrap();
    assert_eq!(
        check(&replica, &unsigned).await,
        Err(invalid(TicketCause::Algorithm))
    );
}

#[tokio::test]
async fn ses_2_4_the_checks_run_in_their_order() {
    let (durable, work, clock) = (Shared::default(), Shared::default(), clock());
    let replica = replica(&durable, &work, &clock, 1).await;
    let ticket = replica.issue(&description(START)).await.unwrap().ticket;
    let (header, payload, _) = parts(&ticket);
    let large = SessionTicket::try_from("a".repeat(4097)).unwrap();
    assert_eq!(
        check(&replica, &large).await,
        Err(invalid(TicketCause::TooLarge))
    );
    let malformed = SessionTicket::try_from("a.b".to_owned()).unwrap();
    assert_eq!(
        check(&replica, &malformed).await,
        Err(invalid(TicketCause::Malformed))
    );
    let mut typed = header.clone();
    typed["typ"] = Value::from("JWT");
    typed["alg"] = Value::from("none");
    let wrong_type = forge(&typed, &payload, 1);
    assert_eq!(
        check(&replica, &wrong_type).await,
        Err(invalid(TicketCause::Type))
    );
    let mut wrong = payload.clone();
    wrong["iss"] = Value::from("https://other.example");
    wrong["env"] = Value::from("test");
    let other_issuer = forge(&header, &wrong, 1);
    assert_eq!(
        check(&replica, &other_issuer).await,
        Err(invalid(TicketCause::Issuer))
    );
    let mut expired = payload.clone();
    expired["exp"] = Value::from(START);
    expired["sub"] = Value::from("someone-else");
    let expired = forge(&header, &expired, 1);
    assert_eq!(
        check(&replica, &expired).await,
        Err(TicketRejection::Expired)
    );
}

#[tokio::test]
async fn ses_2_2_ses_2_10_the_ticket_holds_each_content_and_no_roles_scopes_or_data() {
    let (durable, work, clock) = (Shared::default(), Shared::default(), clock());
    let replica = replica(&durable, &work, &clock, 1).await;
    let issued = replica.issue(&description(START)).await.unwrap();
    let (header, payload, _) = parts(&issued.ticket);
    let contents = [
        ("jti", json!(issued.claims.session_id.as_str())),
        ("sub", json!("u-1842")),
        ("issuer_id", json!("corporate")),
        ("env", json!("prod")),
        ("model", json!("mh-4f2a")),
        ("manifest", json!("m-2026-11-28-01")),
        ("ref", json!("2026-11-28T08:00:00.000000-04:00")),
        ("tz", json!("America/La_Paz")),
        ("kind", json!("current")),
        ("iat", json!(START)),
        ("exp", json!(START + EIGHT_HOURS)),
        ("short", json!(false)),
    ];
    for (claim, value) in &contents {
        assert_eq!(&payload[claim], value, "{claim}");
    }
    let text = payload.to_string();
    for absent in ["role", "scope", "attribute", "region", "sql", "rows"] {
        assert!(!text.contains(absent), "{absent} in {text}");
    }
    for (claim, _) in contents.iter().chain([("iss", json!(null))].iter()) {
        let mut missing = payload.clone();
        missing.as_object_mut().unwrap().remove(*claim);
        assert_eq!(
            check(&replica, &forge(&header, &missing, 1)).await,
            Err(invalid(TicketCause::Malformed)),
            "{claim}"
        );
    }
}

#[tokio::test]
async fn ses_2_10_members_out_of_their_form_are_malformed() {
    let (durable, work, clock) = (Shared::default(), Shared::default(), clock());
    let replica = replica(&durable, &work, &clock, 1).await;
    let ticket = replica.issue(&description(START)).await.unwrap().ticket;
    let (header, payload, _) = parts(&ticket);
    let mutations: Vec<(&str, Value)> = vec![
        ("iat", json!(1.5)),
        ("exp", json!("1795896000")),
        ("jti", json!("0193A1B0-1111-7222-8333-444455556666")),
        ("jti", json!("0193a1b0-1111-4222-8333-444455556666")),
        ("ref", json!("2026-11-28T08:00:00")),
        ("kind", json!("future")),
        ("sub", json!("")),
        ("model", json!(null)),
        ("short", json!("false")),
        ("short", json!(0)),
    ];
    for (name, value) in mutations {
        let mut changed = payload.clone();
        changed[name] = value;
        let forged = forge(&header, &changed, 1);
        assert_eq!(
            check(&replica, &forged).await,
            Err(invalid(TicketCause::Malformed)),
            "{name}"
        );
    }
    let mut short_kid = header.clone();
    short_kid["kid"] = Value::from("abc");
    assert_eq!(
        check(&replica, &forge(&short_kid, &payload, 1)).await,
        Err(invalid(TicketCause::Malformed))
    );
    let segments: Vec<&str> = ticket.as_str().split('.').collect();
    let repeated =
        encode(br#"{"alg":"EdDSA","alg":"EdDSA","kid":"x","typ":"accipiter-session+jwt"}"#);
    let doubled = format!("{repeated}.{}.{}", segments[1], segments[2]);
    assert_eq!(
        check(&replica, &SessionTicket::try_from(doubled).unwrap()).await,
        Err(invalid(TicketCause::Malformed))
    );
    let padded = format!("{}.{}=.{}", segments[0], segments[1], segments[2]);
    assert_eq!(
        check(&replica, &SessionTicket::try_from(padded).unwrap()).await,
        Err(invalid(TicketCause::Malformed))
    );
}

#[tokio::test]
async fn ses_2_10_case_36_an_extra_claim_is_ignored_and_crit_is_malformed() {
    let (durable, work, clock) = (Shared::default(), Shared::default(), clock());
    let replica = replica(&durable, &work, &clock, 1).await;
    let ticket = replica.issue(&description(START)).await.unwrap().ticket;
    let (header, mut payload, _) = parts(&ticket);
    let mut extended = header.clone();
    extended["x5t"] = Value::from("ignored");
    payload["future_claim"] = json!({"any": [1, 2]});
    let extra = forge(&extended, &payload, 1);
    assert_eq!(check(&replica, &extra).await, Ok(()));
    let mut critical = header.clone();
    critical["crit"] = json!(["future_claim"]);
    assert_eq!(
        check(&replica, &forge(&critical, &payload, 1)).await,
        Err(invalid(TicketCause::Malformed))
    );
}

#[tokio::test]
async fn ses_1_5_case_9_a_ticket_of_another_environment_is_rejected() {
    let (durable, work, clock) = (Shared::default(), Shared::default(), clock());
    let test = replica_in("test", &durable, &work, &clock, 1).await;
    let ticket = test.issue(&description(START)).await.unwrap().ticket;
    let prod = replica(&durable, &work, &clock, 1).await;
    assert_eq!(
        check(&prod, &ticket).await,
        Err(invalid(TicketCause::Environment))
    );
}

#[tokio::test]
async fn ses_7_1_case_10_an_expired_ticket_without_clock_tolerance() {
    let (durable, work, clock) = (Shared::default(), Shared::default(), clock());
    let replica = replica(&durable, &work, &clock, 1).await;
    let ticket = replica.issue(&description(START)).await.unwrap().ticket;
    for _ in 0..(EIGHT_HOURS / 5 - 1) {
        advance(&clock, 5);
        replica.poll_if_due().await;
    }
    advance(&clock, 4);
    assert_eq!(check(&replica, &ticket).await, Ok(()));
    advance(&clock, 1);
    let rejection = check(&replica, &ticket).await.unwrap_err();
    assert_eq!(rejection, TicketRejection::Expired);
    assert_eq!(rejection.code(), ErrorCode::SesExpired);
    assert_eq!(rejection.cause(), None);
}

#[tokio::test]
async fn ses_1_6_case_13_tickets_keep_working_after_a_restart() {
    let (durable, work, clock) = (Shared::default(), Shared::default(), clock());
    let before = replica(&durable, &work, &clock, 1).await;
    let ticket = before.issue(&description(START)).await.unwrap().ticket;
    drop(before);
    let after = replica(&durable, &work, &clock, 1).await;
    assert_eq!(check(&after, &ticket).await, Ok(()));
}

#[tokio::test]
async fn ses_1_6_case_14_the_ticket_of_one_replica_works_on_the_other() {
    let (durable, work, clock) = (Shared::default(), Shared::default(), clock());
    let first = replica(&durable, &work, &clock, 1).await;
    let second = replica(&durable, &work, &clock, 1).await;
    let ticket = first.issue(&description(START)).await.unwrap().ticket;
    assert_eq!(check(&second, &ticket).await, Ok(()));
    let keys = durable.0.keys();
    assert_eq!(keys, [format!("session-keys/{}.json", kid_of(1))]);
    assert_eq!(work.0.keys(), Vec::<String>::new());
}

#[tokio::test]
async fn ses_2_6_every_rejection_has_its_client_code() {
    for cause in TicketCause::ALL {
        let rejection = invalid(*cause);
        assert_eq!(rejection.code(), ErrorCode::SesTicketInvalid);
        assert_eq!(rejection.cause(), Some(*cause));
    }
    assert_eq!(TicketRejection::Expired.code(), ErrorCode::SesExpired);
    assert_eq!(
        TicketRejection::Unavailable.code(),
        ErrorCode::SesUnavailable
    );
    assert_eq!(
        TicketRejection::Storage(StoreError::Unavailable).code(),
        ErrorCode::OpsStorageUnavailable
    );
}

#[tokio::test]
async fn ses_2_8_no_part_of_a_ticket_appears_in_debug_or_errors() {
    let (durable, work, clock) = (Shared::default(), Shared::default(), clock());
    let replica = replica(&durable, &work, &clock, 1).await;
    let issued = replica.issue(&description(START)).await.unwrap();
    let mut texts = vec![
        format!("{issued:?}"),
        format!("{:?}", issued.ticket),
        format!("{:?}", issued.claims),
        format!("{:?}", key(1)),
    ];
    for cause in TicketCause::ALL {
        texts.push(format!("{:?} {}", invalid(*cause), invalid(*cause)));
    }
    for rejection in [TicketRejection::Expired, TicketRejection::Unavailable] {
        texts.push(format!("{rejection:?} {rejection}"));
    }
    for error in [IssueError::Description, IssueError::Internal] {
        texts.push(format!("{error:?} {error}"));
    }
    for segment in issued.ticket.as_str().split('.') {
        for text in &texts {
            assert!(!text.contains(segment), "{text}");
        }
    }
    assert!(format!("{:?}", issued.claims).contains(issued.claims.session_id.as_str()));
    assert_eq!(issued.claims.kind, SessionKind::Current);
}
