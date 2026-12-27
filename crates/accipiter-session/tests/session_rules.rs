//! What a session is (SES-1.1, SES-1.3, SES-1.4) and what a session in the past uses (SES-4.3),
//! against stores in memory, test implementations of the ports and the example manifests Mergus
//! publishes (TST-3.5).

#![cfg(test)]

mod common;

use accipiter_contracts::SessionTicket;
use accipiter_contracts::documents::session::{
    OpenSessionBody, PastPublication, RenewSessionBody, Session, SessionKind,
};
use accipiter_ports::{RequestedPin, SessionOperation, SessionPin, Sessions};
use common::parts;
use common::world::*;

async fn pin(world: &World, presented: &SessionTicket) -> SessionPin {
    let requested = RequestedPin {
        reference_time: None,
        time_zone: None,
    };
    world
        .service
        .pin(&owner(), presented, requested)
        .await
        .unwrap()
}

/// The four values a session pins, as a request that presents its ticket uses them.
fn pinned_values(pinned: &SessionPin) -> (String, String, String, String) {
    (
        pinned.model.version().as_str().to_owned(),
        pinned.publication.manifest_id().as_str().to_owned(),
        pinned.reference_time.as_str().to_owned(),
        pinned.time_zone.clone(),
    )
}

/// The four values the session `opened` states.
fn opened_values(opened: &Session) -> (String, String, String, String) {
    (
        opened.model.as_str().to_owned(),
        opened.manifest_id.as_str().to_owned(),
        opened.reference_time.as_str().to_owned(),
        opened.time_zone.as_str().to_owned(),
    )
}

/// A session in the past over the first example publication.
fn past_over_first(world: &World) -> OpenSessionBody {
    let first = world.catalog_publications.0.manifest_id.as_str();
    OpenSessionBody {
        past: Some(PastPublication::ManifestId(text(first))),
        ..OpenSessionBody::default()
    }
}

/// The `kind` member of the payload of `presented`.
fn ticket_kind(presented: &SessionTicket) -> String {
    let (_, payload, _) = parts(presented);
    payload["kind"].as_str().unwrap().to_owned()
}

#[tokio::test]
async fn ses_1_1_every_request_with_the_ticket_uses_exactly_its_four_values() {
    let Some(world) = world_at(SECOND_ADOPTED, true).await else {
        return;
    };
    let body = OpenSessionBody {
        time_zone: Some(text("Europe/Madrid")),
        reference_time: Some(instant("2026-11-30T09:15:00.250000+01:00")),
        ..OpenSessionBody::default()
    };
    let opened = world.open(body).await.unwrap();
    let presented = ticket(&opened);
    let expected = opened_values(&opened);
    assert_eq!(
        expected,
        (
            MODEL.to_owned(),
            world.catalog_publications.1.manifest_id.as_str().to_owned(),
            "2026-11-30T09:15:00.250000+01:00".to_owned(),
            "Europe/Madrid".to_owned(),
        )
    );
    for _ in 0..3 {
        assert_eq!(pinned_values(&pin(&world, &presented).await), expected);
        world.advance(600).await;
    }
}

#[tokio::test]
async fn ses_1_3_no_operation_modifies_a_session_and_renewing_creates_another() {
    let Some(world) = world().await else { return };
    let opened = world.open(OpenSessionBody::default()).await.unwrap();
    let presented = ticket(&opened);
    let before = pinned_values(&pin(&world, &presented).await);
    *world.models.0.lock().unwrap() = Some(NEXT_MODEL.to_owned());
    let first = world.catalog_publications.0.clone();
    world
        .publications
        .adopt(first, seconds(SECOND_ADOPTED + 60));
    for operation in [SessionOperation::Describe, SessionOperation::News] {
        world.call(operation, Some(&presented)).await.unwrap();
    }
    let renewed = world
        .call(
            SessionOperation::Renew(RenewSessionBody::default()),
            Some(&presented),
        )
        .await
        .unwrap();
    let renewed = session(renewed.reply);
    assert_ne!(renewed.session_id, opened.session_id);
    assert_ne!(ticket(&renewed), presented);
    assert_eq!(renewed.model.as_str(), NEXT_MODEL);
    let after = pin(&world, &presented).await;
    assert_eq!(after.session_id, opened.session_id);
    assert_eq!(pinned_values(&after), before);
    let described = world
        .call(SessionOperation::Describe, Some(&presented))
        .await
        .unwrap();
    assert_eq!(opened_values(&session(described.reply)), before);
}

#[tokio::test]
async fn ses_1_4_every_table_of_a_session_is_read_from_one_publication() {
    let Some(world) = world().await else { return };
    let (first, second) = world.catalog_publications.clone();
    let opened = world.open(past_over_first(&world)).await.unwrap();
    let presented = ticket(&opened);
    world
        .publications
        .adopt(second, seconds(SECOND_ADOPTED + 60));
    let pinned = pin(&world, &presented).await;
    assert_eq!(pinned.publication.manifest_id(), &first.manifest_id);
    let expected = first.adopted(pinned.publication.adopted_at());
    assert_eq!(pinned.publication.catalog(), expected.catalog());
    let manifest = pinned.publication.manifest().unwrap();
    assert_eq!(manifest.tables, first.tables);
    assert_ne!(manifest.tables.len(), 0);
}

#[tokio::test]
async fn ses_4_3_a_session_in_the_past_uses_today_s_active_model_and_is_marked_past() {
    let Some(world) = world().await else { return };
    *world.models.0.lock().unwrap() = Some(NEXT_MODEL.to_owned());
    let opened = world.open(past_over_first(&world)).await.unwrap();
    assert_eq!(opened.kind, SessionKind::Past);
    assert_eq!(opened.model.as_str(), NEXT_MODEL);
    let presented = ticket(&opened);
    assert_eq!(ticket_kind(&presented), "past");
    let pinned = pin(&world, &presented).await;
    assert!(pinned.past);
    assert_eq!(pinned.model.version().as_str(), NEXT_MODEL);
    let current = world.open(OpenSessionBody::default()).await.unwrap();
    assert_eq!(current.kind, SessionKind::Current);
    assert_eq!(ticket_kind(&ticket(&current)), "current");
}
