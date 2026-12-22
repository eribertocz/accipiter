//! Describing, the news of, renewing and closing a session (SES-5, SES-7.1, SES-7.2), against
//! stores in memory, test implementations of the ports and the example manifests Mergus publishes
//! (TST-3.5).

#![cfg(test)]

mod common;

use std::num::NonZeroU64;
use std::sync::atomic::Ordering;

use accipiter_contracts::codes::ErrorCode;
use accipiter_contracts::documents::session::{
    OpenSessionBody, PastPublication, RenewSessionBody, SessionChange, SessionKind,
};
use accipiter_ports::{SessionOperation, SessionReply, Sessions};
use common::world::*;

#[tokio::test]
async fn ses_5_7_describing_without_a_ticket_is_invalid_with_the_cause_missing() {
    let Some(world) = world().await else { return };
    for operation in [
        SessionOperation::Describe,
        SessionOperation::News,
        SessionOperation::Renew(RenewSessionBody::default()),
        SessionOperation::Close,
    ] {
        let answered = world.call(operation, None).await;
        assert_eq!(answered, Err(invalid("ACC_SES_TICKET_MISSING")));
    }
}

#[tokio::test]
async fn ses_5_2_news_after_mergus_publishes_says_data() {
    let Some(world) = world().await else { return };
    let first = world.catalog_publications.0.manifest_id.clone();
    let body = OpenSessionBody {
        past: Some(PastPublication::ManifestId(text(first.as_str()))),
        ..OpenSessionBody::default()
    };
    let opened = world.open(body).await.unwrap();
    let news = world
        .call(SessionOperation::News, Some(&ticket(&opened)))
        .await
        .unwrap();
    let SessionReply::News(news) = news.reply else {
        panic!("news expected")
    };
    assert_eq!(news.session_id, opened.session_id);
    assert_eq!(news.changed, vec![SessionChange::Data]);
    assert!(news.usable);
    *world.models.0.lock().unwrap() = Some(NEXT_MODEL.to_owned());
    let news = world
        .call(SessionOperation::News, Some(&ticket(&opened)))
        .await
        .unwrap();
    let SessionReply::News(news) = news.reply else {
        panic!("news expected")
    };
    assert_eq!(
        news.changed,
        vec![SessionChange::Data, SessionChange::Model]
    );
}

#[tokio::test]
async fn ses_5_3_renewing_gives_a_new_ticket_says_what_changed_and_keeps_the_previous() {
    let Some(world) = world().await else { return };
    let opened = world.open(OpenSessionBody::default()).await.unwrap();
    *world.models.0.lock().unwrap() = Some(NEXT_MODEL.to_owned());
    let previous = ticket(&opened);
    let renewed = world
        .call(
            SessionOperation::Renew(RenewSessionBody::default()),
            Some(&previous),
        )
        .await
        .unwrap();
    assert_eq!(renewed.record.presented, Some(opened.session_id.clone()));
    let renewed = session(renewed.reply);
    assert_ne!(renewed.session_id, opened.session_id);
    assert_eq!(renewed.model.as_str(), NEXT_MODEL);
    assert_eq!(
        renewed
            .changed
            .as_ref()
            .map(|changed| changed.items().to_vec()),
        Some(vec![SessionChange::Model])
    );
    assert!(renewed.ticket.is_some());
    let described = world
        .call(SessionOperation::Describe, Some(&previous))
        .await
        .unwrap();
    assert_eq!(session(described.reply).model.as_str(), MODEL);
}

#[tokio::test]
async fn ses_5_4_renewing_keeps_the_time_zone_and_takes_the_requested_reference_time() {
    let Some(world) = world_at(SECOND_ADOPTED, true).await else {
        return;
    };
    let body = OpenSessionBody {
        time_zone: Some(text("Europe/Madrid")),
        duration_seconds: NonZeroU64::new(600),
        ..OpenSessionBody::default()
    };
    let opened = world.open(body).await.unwrap();
    let renew = RenewSessionBody {
        reference_time: Some(instant("2026-11-30T09:00:00+01:00")),
    };
    let renewed = world
        .call(SessionOperation::Renew(renew), Some(&ticket(&opened)))
        .await
        .unwrap();
    let renewed = session(renewed.reply);
    assert_eq!(renewed.time_zone.as_str(), "Europe/Madrid");
    assert_eq!(renewed.reference_time.as_str(), "2026-11-30T09:00:00+01:00");
    assert_eq!(renewed.expires_at.as_str(), "2026-11-30T20:00:00Z");
    assert_eq!(
        renewed.changed.map(|changed| changed.items().len()),
        Some(0)
    );
}

#[tokio::test]
async fn ses_5_5_renewing_a_session_in_the_past_gives_a_current_one() {
    let Some(world) = world().await else { return };
    let first = world.catalog_publications.0.manifest_id.clone();
    let body = OpenSessionBody {
        past: Some(PastPublication::ManifestId(text(first.as_str()))),
        ..OpenSessionBody::default()
    };
    let opened = world.open(body).await.unwrap();
    let renewed = world
        .call(
            SessionOperation::Renew(RenewSessionBody::default()),
            Some(&ticket(&opened)),
        )
        .await
        .unwrap();
    let renewed = session(renewed.reply);
    assert_eq!(renewed.kind, SessionKind::Current);
    assert_eq!(
        renewed.manifest_id.as_str(),
        world.catalog_publications.1.manifest_id.as_str()
    );
    assert_eq!(
        renewed.changed.map(|changed| changed.items().to_vec()),
        Some(vec![SessionChange::Data])
    );
}

#[tokio::test]
async fn ses_5_6_an_expired_ticket_renews_within_the_window_and_not_after() {
    let Some(world) = world().await else { return };
    let opened = world.open(OpenSessionBody::default()).await.unwrap();
    let previous = ticket(&opened);
    world.advance(9 * HOUR).await;
    let renewed = world
        .call(
            SessionOperation::Renew(RenewSessionBody::default()),
            Some(&previous),
        )
        .await;
    assert!(renewed.is_ok());
    let news = world
        .call(SessionOperation::News, Some(&previous))
        .await
        .unwrap();
    let SessionReply::News(news) = news.reply else {
        panic!("news expected")
    };
    assert!(!news.usable);
    let closed = world.call(SessionOperation::Close, Some(&previous)).await;
    assert_eq!(closed, Err(refused(ErrorCode::SesExpired)));
    world.advance(24 * HOUR).await;
    for operation in [
        SessionOperation::Describe,
        SessionOperation::News,
        SessionOperation::Renew(RenewSessionBody::default()),
    ] {
        let answered = world.call(operation, Some(&previous)).await;
        assert_eq!(answered, Err(refused(ErrorCode::SesExpired)));
    }
}

#[tokio::test]
async fn ses_7_1_an_expired_ticket_is_rejected_after_the_window() {
    let Some(world) = world().await else { return };
    let opened = world.open(OpenSessionBody::default()).await.unwrap();
    world.advance(8 * HOUR + 24 * HOUR).await;
    let described = world
        .call(SessionOperation::Describe, Some(&ticket(&opened)))
        .await;
    assert_eq!(described, Err(refused(ErrorCode::SesExpired)));
}

#[tokio::test]
async fn ses_7_2_a_closed_session_is_rejected_at_once_and_closing_again_is_invalid() {
    let Some(world) = world().await else { return };
    let opened = world.open(OpenSessionBody::default()).await.unwrap();
    let presented = ticket(&opened);
    let closed = world
        .call(SessionOperation::Close, Some(&presented))
        .await
        .unwrap();
    assert_eq!(closed.reply, SessionReply::Closed);
    assert_eq!(closed.record.session_id, opened.session_id);
    let again = world.call(SessionOperation::Close, Some(&presented)).await;
    assert_eq!(again, Err(invalid("ACC_SES_TICKET_CLOSED")));
    let described = world
        .call(SessionOperation::Describe, Some(&presented))
        .await;
    assert_eq!(described, Err(invalid("ACC_SES_TICKET_CLOSED")));
}

#[tokio::test]
async fn ses_7_2_only_the_owner_closes_its_session() {
    let Some(world) = world().await else { return };
    let opened = world.open(OpenSessionBody::default()).await.unwrap();
    let other = owner_of("corporate", "u-9999");
    let closed = world
        .service
        .answer(&other, &SessionOperation::Close, Some(&ticket(&opened)))
        .await;
    assert_eq!(closed, Err(invalid("ACC_SES_TICKET_OWNER")));
}

#[tokio::test]
async fn ses_5_1_describing_answers_the_expiry_shortened_of_the_ticket() {
    let Some(world) = world().await else { return };
    let long = OpenSessionBody {
        duration_seconds: NonZeroU64::new(30 * 3_600),
        ..OpenSessionBody::default()
    };
    let short = OpenSessionBody {
        duration_seconds: NonZeroU64::new(3_600),
        ..OpenSessionBody::default()
    };
    for (body, shortened) in [(long, true), (short, false)] {
        let opened = world.open(body).await.unwrap();
        assert_eq!(opened.expiry_shortened, shortened);
        let described = world
            .call(SessionOperation::Describe, Some(&ticket(&opened)))
            .await
            .unwrap();
        assert_eq!(session(described.reply).expiry_shortened, shortened);
    }
}

#[tokio::test]
async fn ses_5_1_ses_5_2_a_manifest_gone_from_mergus_is_pinned_state_gone_and_not_usable() {
    let Some(world) = world().await else { return };
    let opened = world.open(OpenSessionBody::default()).await.unwrap();
    let id = world.catalog_publications.1.manifest_id.clone();
    world
        .catalog
        .0
        .objects
        .lock()
        .unwrap()
        .remove(&format!("manifests/{id}.json"));
    let presented = ticket(&opened);
    let described = world
        .call(SessionOperation::Describe, Some(&presented))
        .await;
    assert_eq!(described, Err(refused(ErrorCode::SesPinnedStateGone)));
    let news = world
        .call(SessionOperation::News, Some(&presented))
        .await
        .unwrap();
    let SessionReply::News(news) = news.reply else {
        panic!("news expected")
    };
    assert!(!news.usable);
}

#[tokio::test]
async fn ses_5_1_ses_5_2_an_unreachable_store_answers_its_code() {
    let Some(world) = world().await else { return };
    let opened = world.open(OpenSessionBody::default()).await.unwrap();
    let presented = ticket(&opened);
    world.catalog.0.unreachable.store(true, Ordering::SeqCst);
    for operation in [SessionOperation::Describe, SessionOperation::News] {
        let answered = world.call(operation, Some(&presented)).await;
        assert_eq!(answered, Err(refused(ErrorCode::SesUnavailable)));
    }
}

#[tokio::test]
async fn rcp_6_8a_the_summary_reads_the_ticket_of_the_header_and_answers_its_session() {
    let Some(world) = world().await else { return };
    let missing = world.call(SessionOperation::Summary, None).await;
    assert_eq!(missing, Err(invalid("ACC_SES_TICKET_MISSING")));
    let opened = world.open(OpenSessionBody::default()).await.unwrap();
    let accepted = world
        .call(SessionOperation::Summary, Some(&ticket(&opened)))
        .await
        .unwrap();
    assert_eq!(accepted.reply, SessionReply::SummaryAccepted);
    assert_eq!(accepted.record.session_id, opened.session_id);
    assert_eq!(accepted.record.pinned.time_zone, opened.time_zone.as_str());
    let other = owner_of("corporate", "u-9999");
    let refused_owner = world
        .service
        .answer(&other, &SessionOperation::Summary, Some(&ticket(&opened)))
        .await;
    assert_eq!(refused_owner, Err(invalid("ACC_SES_TICKET_OWNER")));
}

#[tokio::test]
async fn rcp_6_8a_the_summary_of_an_expired_ticket_answers_expired() {
    let Some(world) = world().await else { return };
    let opened = world.open(OpenSessionBody::default()).await.unwrap();
    world.advance(9 * HOUR).await;
    let summary = world
        .call(SessionOperation::Summary, Some(&ticket(&opened)))
        .await;
    assert_eq!(summary, Err(refused(ErrorCode::SesExpired)));
}
