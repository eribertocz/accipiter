//! Opening a session, now or in the past (SES-3, SES-4), against stores in memory, test
//! implementations of the ports and the example manifests Mergus publishes (TST-3.5).

#![cfg(test)]

mod common;

use std::num::NonZeroU64;
use std::sync::Arc;
use std::sync::atomic::Ordering;

use accipiter_contracts::codes::ErrorCode;
use accipiter_contracts::documents::session::{
    OpenSessionBody, PastPublication, Session, SessionKind,
};
use accipiter_ports::SessionOperation;
use accipiter_session::Publications;
use common::world::*;

#[tokio::test]
async fn ses_3_2_ses_3_8_opening_pins_the_current_state_and_answers_the_ticket() {
    let Some(world) = world().await else { return };
    let opened = world.open(OpenSessionBody::default()).await.unwrap();
    let second = &world.catalog_publications.1;
    assert_eq!(opened.kind, SessionKind::Current);
    assert_eq!(opened.model.as_str(), MODEL);
    assert_eq!(opened.manifest_id.as_str(), second.manifest_id.as_str());
    assert_eq!(opened.published_at, second.published_at);
    assert_eq!(opened.expires_at.as_str(), "2026-11-30T20:00:00Z");
    assert!(!opened.expiry_shortened);
    assert!(opened.has_live_tables);
    assert!(opened.ticket.is_some());
    assert!(opened.changed.is_none());
    let value = serde_json::to_value(&opened).unwrap();
    assert_eq!(value["contract"], "accipiter.session");
    assert_eq!(value["contract_version"], "1.0.0");
    assert!(accipiter_contracts::read_value::<Session>(&value).is_ok());
}

#[tokio::test]
async fn ses_3_3_without_a_time_zone_the_business_time_zone_is_described() {
    let Some(world) = world().await else { return };
    let opened = world.open(OpenSessionBody::default()).await.unwrap();
    assert_eq!(opened.time_zone.as_str(), "America/La_Paz");
    let described = world
        .call(SessionOperation::Describe, Some(&ticket(&opened)))
        .await
        .unwrap();
    assert_eq!(
        session(described.reply).time_zone.as_str(),
        "America/La_Paz"
    );
}

#[tokio::test]
async fn ses_3_4_a_time_zone_the_deployment_does_not_allow_is_rejected() {
    let Some(world) = world().await else { return };
    let body = OpenSessionBody {
        time_zone: Some(text("Europe/Madrid")),
        ..OpenSessionBody::default()
    };
    let opened = world.open(body).await;
    assert_eq!(opened, Err(refused(ErrorCode::SesTimeZoneNotAllowed)));
}

#[tokio::test]
async fn ses_3_3_an_allowed_time_zone_is_taken_and_an_unknown_one_is_rejected() {
    let Some(world) = world_at(SECOND_ADOPTED, true).await else {
        return;
    };
    let with = |zone: &str| OpenSessionBody {
        time_zone: Some(text(zone)),
        ..OpenSessionBody::default()
    };
    let opened = world.open(with("Europe/Madrid")).await.unwrap();
    assert_eq!(opened.time_zone.as_str(), "Europe/Madrid");
    let unknown = world.open(with("Mars/Olympus")).await;
    assert_eq!(unknown, Err(refused(ErrorCode::SesTimeZoneUnknown)));
    let other_case = world.open(with("europe/madrid")).await;
    assert_eq!(other_case, Err(refused(ErrorCode::SesTimeZoneUnknown)));
}

#[tokio::test]
async fn ses_3_11_a_time_zone_not_allowed_and_unknown_is_not_allowed() {
    let Some(world) = world().await else { return };
    let body = OpenSessionBody {
        time_zone: Some(text("Mars/Olympus")),
        ..OpenSessionBody::default()
    };
    let opened = world.open(body).await;
    assert_eq!(opened, Err(refused(ErrorCode::SesTimeZoneNotAllowed)));
}

#[tokio::test]
async fn ses_3_3_until_the_list_is_read_opening_is_unavailable_and_reads_it_again() {
    let Some(world) = world().await else { return };
    let names = world.time_zones.0.lock().unwrap().take();
    let opened = world.open(OpenSessionBody::default()).await;
    assert_eq!(opened, Err(refused(ErrorCode::SesUnavailable)));
    *world.time_zones.0.lock().unwrap() = names;
    assert!(world.open(OpenSessionBody::default()).await.is_ok());
    world.time_zones.0.lock().unwrap().take();
    assert!(world.open(OpenSessionBody::default()).await.is_ok());
}

#[tokio::test]
async fn ses_3_11_the_time_zone_comes_before_the_model_and_the_model_before_the_publication() {
    let Some(world) = world().await else { return };
    world.models.0.lock().unwrap().take();
    let body = OpenSessionBody {
        time_zone: Some(text("UTC")),
        ..OpenSessionBody::default()
    };
    let opened = world.open(body).await;
    assert_eq!(opened, Err(refused(ErrorCode::SesTimeZoneNotAllowed)));
    let unknown_past = OpenSessionBody {
        past: Some(PastPublication::ManifestId(text("unknown"))),
        ..OpenSessionBody::default()
    };
    let opened = world.open(unknown_past).await;
    assert_eq!(opened, Err(refused(ErrorCode::RecNoActiveModel)));
}

#[tokio::test]
async fn ses_3_9_without_an_active_model_or_a_publication_opening_fails_as_rec_5_3() {
    let Some(world) = world().await else { return };
    world.models.0.lock().unwrap().take();
    let opened = world.open(OpenSessionBody::default()).await;
    assert_eq!(opened, Err(refused(ErrorCode::RecNoActiveModel)));
    *world.models.0.lock().unwrap() = Some(MODEL.to_owned());
    let empty = Arc::new(Publications::new());
    let _ = &world.publications;
    let Some(without) = world_without_publication(empty).await else {
        return;
    };
    let opened = without.open(OpenSessionBody::default()).await;
    assert_eq!(opened, Err(refused(ErrorCode::RecNoDataPublication)));
}

#[tokio::test]
async fn ses_3_5_the_reference_time_is_the_text_sent_or_the_instant_of_opening() {
    let Some(world) = world().await else { return };
    let opened = world.open(OpenSessionBody::default()).await.unwrap();
    assert_eq!(
        opened.reference_time.as_str(),
        "2026-11-30T12:00:00.000000Z"
    );
    let body = OpenSessionBody {
        reference_time: Some(instant("2026-11-30T08:00:00-04:00")),
        ..OpenSessionBody::default()
    };
    let opened = world.open(body).await.unwrap();
    assert_eq!(opened.reference_time.as_str(), "2026-11-30T08:00:00-04:00");
}

#[tokio::test]
async fn ses_3_6_a_duration_above_the_maximum_is_reduced_and_said() {
    let Some(world) = world().await else { return };
    let body = OpenSessionBody {
        duration_seconds: NonZeroU64::new(30 * 3_600),
        ..OpenSessionBody::default()
    };
    let opened = world.open(body).await.unwrap();
    assert_eq!(opened.expires_at.as_str(), "2026-12-01T12:00:00Z");
    assert!(opened.expiry_shortened);
    let body = OpenSessionBody {
        duration_seconds: NonZeroU64::new(3_600),
        ..OpenSessionBody::default()
    };
    let opened = world.open(body).await.unwrap();
    assert_eq!(opened.expires_at.as_str(), "2026-11-30T13:00:00Z");
    assert!(!opened.expiry_shortened);
}

#[tokio::test]
async fn ses_3_7_the_expiry_stops_an_hour_before_readable_until() {
    let Some(world) = world_at(READABLE_UNTIL - 3 * HOUR, false).await else {
        return;
    };
    let opened = world.open(OpenSessionBody::default()).await.unwrap();
    assert_eq!(opened.expires_at.as_str(), "2026-12-06T11:00:00Z");
    assert!(opened.expiry_shortened);
    world.advance(2 * HOUR).await;
    let opened = world.open(OpenSessionBody::default()).await;
    assert_eq!(opened, Err(refused(ErrorCode::SesPublicationNotAvailable)));
}

#[tokio::test]
async fn ses_4_1_ses_4_3_a_session_in_the_past_by_manifest_id_is_past_and_takes_its_published_at() {
    let Some(world) = world().await else { return };
    let first = world.catalog_publications.0.clone();
    let body = OpenSessionBody {
        past: Some(PastPublication::ManifestId(text(
            first.manifest_id.as_str(),
        ))),
        ..OpenSessionBody::default()
    };
    let opened = world.open(body).await.unwrap();
    assert_eq!(opened.kind, SessionKind::Past);
    assert_eq!(opened.manifest_id.as_str(), first.manifest_id.as_str());
    assert_eq!(opened.reference_time, first.published_at);
    assert!(!opened.has_live_tables);
}

#[tokio::test]
async fn ses_4_1_a_session_in_the_past_by_instant_takes_the_last_adopted_before_it() {
    let Some(world) = world().await else { return };
    let (first, second) = world.catalog_publications.clone();
    let at = |text: &str| OpenSessionBody {
        past: Some(PastPublication::At(instant(text))),
        ..OpenSessionBody::default()
    };
    let opened = world.open(at("2026-11-30T07:59:59-04:00")).await.unwrap();
    assert_eq!(opened.manifest_id.as_str(), first.manifest_id.as_str());
    assert_eq!(opened.reference_time.as_str(), "2026-11-30T07:59:59-04:00");
    assert_eq!(opened.kind, SessionKind::Past);
    let opened = world.open(at("2026-11-30T12:00:00Z")).await.unwrap();
    assert_eq!(opened.manifest_id.as_str(), second.manifest_id.as_str());
    assert!(opened.has_live_tables);
}

#[tokio::test]
async fn ses_4_2_a_publication_outside_the_list_is_not_available() {
    let Some(world) = world().await else { return };
    let unknown = OpenSessionBody {
        past: Some(PastPublication::ManifestId(text(
            "0000000000000000aaaaaaaaaaaaaaaa",
        ))),
        ..OpenSessionBody::default()
    };
    let opened = world.open(unknown).await;
    assert_eq!(opened, Err(refused(ErrorCode::SesPublicationNotAvailable)));
    let before = OpenSessionBody {
        past: Some(PastPublication::At(instant("2026-11-29T11:59:59Z"))),
        ..OpenSessionBody::default()
    };
    let opened = world.open(before).await;
    assert_eq!(opened, Err(refused(ErrorCode::SesPublicationNotAvailable)));
}

#[tokio::test]
async fn ses_4_4_a_model_incompatible_with_the_publication_is_rejected() {
    let Some(world) = world().await else { return };
    world.compatibility.0.store(true, Ordering::SeqCst);
    let first = world.catalog_publications.0.manifest_id.clone();
    let body = OpenSessionBody {
        past: Some(PastPublication::ManifestId(text(first.as_str()))),
        ..OpenSessionBody::default()
    };
    let opened = world.open(body).await;
    assert_eq!(opened, Err(refused(ErrorCode::SesModelIncompatible)));
    assert!(world.open(OpenSessionBody::default()).await.is_ok());
}

#[tokio::test]
async fn ses_4_5_the_expiry_in_the_past_follows_the_chosen_publication() {
    let Some(world) = world_at(READABLE_UNTIL - 2 * HOUR, false).await else {
        return;
    };
    let first = world.catalog_publications.0.manifest_id.clone();
    let body = OpenSessionBody {
        past: Some(PastPublication::ManifestId(text(first.as_str()))),
        ..OpenSessionBody::default()
    };
    let opened = world.open(body).await.unwrap();
    assert_eq!(opened.expires_at.as_str(), "2026-12-06T11:00:00Z");
    assert!(opened.expiry_shortened);
}

#[tokio::test]
async fn ses_4_6_ses_5_1_describing_states_the_live_tables_and_changes_nothing() {
    let Some(world) = world().await else { return };
    let opened = world.open(OpenSessionBody::default()).await.unwrap();
    let described = world
        .call(SessionOperation::Describe, Some(&ticket(&opened)))
        .await
        .unwrap();
    assert_eq!(described.record.session_id, opened.session_id);
    assert_eq!(described.record.presented, None);
    let described = session(described.reply);
    assert!(described.ticket.is_none());
    assert!(described.changed.is_none());
    assert!(described.has_live_tables);
    let mut expected = opened.clone();
    expected.ticket = None;
    assert_eq!(described, expected);
}

#[tokio::test]
async fn ses_4_2_a_lookup_that_cannot_reach_a_store_answers_the_code_of_that_store() {
    let Some(world) = world().await else { return };
    let first = world.catalog_publications.0.manifest_id.clone();
    world.catalog.0.unreachable.store(true, Ordering::SeqCst);
    let by_manifest = OpenSessionBody {
        past: Some(PastPublication::ManifestId(text(first.as_str()))),
        ..OpenSessionBody::default()
    };
    let opened = world.open(by_manifest).await;
    assert_eq!(opened, Err(refused(ErrorCode::SesUnavailable)));
    world.catalog.0.unreachable.store(false, Ordering::SeqCst);
    world.durable.0.lists_fail.store(true, Ordering::SeqCst);
    let by_instant = OpenSessionBody {
        past: Some(PastPublication::At(instant("2026-11-30T12:00:00Z"))),
        ..OpenSessionBody::default()
    };
    let opened = world.open(by_instant).await;
    assert_eq!(opened, Err(refused(ErrorCode::OpsStorageUnavailable)));
}

#[tokio::test]
async fn ses_4_2_an_entry_whose_manifest_is_gone_is_not_available() {
    let Some(world) = world().await else { return };
    let first = world.catalog_publications.0.manifest_id.clone();
    world
        .catalog
        .0
        .objects
        .lock()
        .unwrap()
        .remove(&format!("manifests/{first}.json"));
    let body = OpenSessionBody {
        past: Some(PastPublication::ManifestId(text(first.as_str()))),
        ..OpenSessionBody::default()
    };
    let opened = world.open(body).await;
    assert_eq!(opened, Err(refused(ErrorCode::SesPublicationNotAvailable)));
}
