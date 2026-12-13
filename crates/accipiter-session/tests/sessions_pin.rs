//! The pin of a query that presents a ticket (REC-5.1, SES-2.4 to SES-2.6, SES-7.1 to SES-7.4,
//! decision 0101), against stores in memory, test implementations of the ports and the example
//! manifests Mergus publishes (TST-3.5).

#![cfg(test)]

mod common;

use std::sync::atomic::Ordering;
use std::time::Duration;

use accipiter_contracts::codes::ErrorCode;
use accipiter_contracts::documents::session::OpenSessionBody;
use accipiter_contracts::{SessionTicket, Timestamp};
use accipiter_ports::{
    Identity, RequestedPin, SessionOperation, SessionPin, SessionRefusal, Sessions,
};
use accipiter_session::{AdoptionList, MergusEnvironment, SessionService, SessionServices};
use common::Shared;
use common::world::*;
use std::sync::Arc;

/// A model version the registry of the tests does not have.
const UNREGISTERED: &str = "6d4e6d4e6d4e6d4e6d4e6d4e6d4e6d4e6d4e6d4e6d4e6d4e6d4e6d4e6d4e6d4e";

const NOTHING: RequestedPin<'static> = RequestedPin {
    reference_time: None,
    time_zone: None,
};

async fn pin_as(
    world: &World,
    owner: &Identity,
    ticket: &SessionTicket,
    requested: RequestedPin<'_>,
) -> Result<SessionPin, SessionRefusal> {
    world
        .service
        .pin(owner, ticket, requested)
        .await
        .map_err(|refused| refused.refusal)
}

async fn pin(world: &World, ticket: &SessionTicket) -> Result<SessionPin, SessionRefusal> {
    pin_as(world, &owner(), ticket, NOTHING).await
}

/// The session functions of `world` over a new list of adoptions, which has read no entry yet:
/// another replica of the same stores.
fn fresh_service(world: &World) -> SessionService<Shared, Shared> {
    service_over(world, world.durable.clone())
}

/// The session functions of `world` over the list of adoptions of the durable place `durable`.
fn service_over(world: &World, durable: Shared) -> SessionService<Shared, Shared> {
    let services = SessionServices {
        publications: world.publications.clone(),
        adoptions: Arc::new(AdoptionList::new(
            durable,
            world.catalog.clone(),
            MergusEnvironment::new("prod").unwrap(),
        )),
        models: world.models.clone(),
        versions: Arc::new(TestVersions),
        compatibility: world.compatibility.clone(),
        time_zones: world.time_zones.clone(),
        clock: world.clock.clone(),
    };
    SessionService::new(world.tickets.clone(), services, session_settings(false))
}

/// The key of the manifest of the publication offered in the catalog of the tests.
fn offered_manifest_key(world: &World) -> String {
    let id = world.catalog_publications.1.manifest_id.as_str();
    format!("manifests/{id}.json")
}

#[tokio::test]
async fn rec_5_1_a_valid_ticket_pins_its_model_publication_reference_time_and_time_zone() {
    let Some(world) = world().await else { return };
    let opened = world.open(OpenSessionBody::default()).await.unwrap();
    let pinned = pin(&world, &ticket(&opened)).await.unwrap();
    assert_eq!(pinned.session_id, opened.session_id);
    assert_eq!(pinned.model.version().as_str(), MODEL);
    assert_eq!(
        pinned.publication.manifest_id().as_str(),
        world.catalog_publications.1.manifest_id.as_str()
    );
    let manifest = pinned.publication.manifest().unwrap();
    assert_eq!(manifest.published_at, opened.published_at);
    assert_eq!(pinned.reference_time, opened.reference_time);
    assert_eq!(pinned.time_zone, opened.time_zone.as_str());
    assert!(!pinned.past);
}

#[tokio::test]
async fn rec_5_1_a_later_model_and_publication_do_not_replace_the_pin() {
    let Some(world) = world().await else { return };
    let first = world.catalog_publications.0.manifest_id.clone();
    let body = OpenSessionBody {
        past: Some(
            accipiter_contracts::documents::session::PastPublication::ManifestId(text(
                first.as_str(),
            )),
        ),
        ..OpenSessionBody::default()
    };
    let opened = world.open(body).await.unwrap();
    *world.models.0.lock().unwrap() = Some(NEXT_MODEL.to_owned());
    let pinned = pin(&world, &ticket(&opened)).await.unwrap();
    assert_eq!(pinned.model.version().as_str(), MODEL);
    assert_eq!(pinned.publication.manifest_id(), &first);
    assert!(pinned.past);
}

#[tokio::test]
async fn rec_5_1_a_reference_time_or_time_zone_other_than_the_ticket_s_conflicts() {
    let Some(world) = world().await else { return };
    let opened = world.open(OpenSessionBody::default()).await.unwrap();
    let ticket = ticket(&opened);
    let same = RequestedPin {
        reference_time: Some(&opened.reference_time),
        time_zone: Some(opened.time_zone.as_str()),
    };
    assert!(pin_as(&world, &owner(), &ticket, same).await.is_ok());
    let conflict = refused(ErrorCode::RecSessionConflict);
    let zone = RequestedPin {
        time_zone: Some("UTC"),
        ..NOTHING
    };
    assert_eq!(pin_as(&world, &owner(), &ticket, zone).await, Err(conflict));
    let same_instant = Timestamp::try_from(
        opened
            .reference_time
            .as_str()
            .replace("-04:00", "-03:00")
            .replace('Z', "+00:00"),
    )
    .unwrap();
    assert_ne!(same_instant, opened.reference_time);
    let reference_time = RequestedPin {
        reference_time: Some(&same_instant),
        ..NOTHING
    };
    assert_eq!(
        pin_as(&world, &owner(), &ticket, reference_time).await,
        Err(conflict),
        "compared as text, byte for byte"
    );
}

#[tokio::test]
async fn rec_5_1_the_conflict_comes_before_the_gone_triggers() {
    let Some(world) = world().await else { return };
    let opened = world.open(OpenSessionBody::default()).await.unwrap();
    let key = offered_manifest_key(&world);
    world.catalog.0.objects.lock().unwrap().remove(&key);
    let zone = RequestedPin {
        time_zone: Some("UTC"),
        ..NOTHING
    };
    assert_eq!(
        pin_as(&world, &owner(), &ticket(&opened), zone).await,
        Err(refused(ErrorCode::RecSessionConflict))
    );
}

#[tokio::test]
async fn ses_2_5_a_ticket_presented_by_another_identity_is_invalid() {
    let Some(world) = world().await else { return };
    let opened = world.open(OpenSessionBody::default()).await.unwrap();
    let other = owner_of("corporate", "u-9999");
    assert_eq!(
        pin_as(&world, &other, &ticket(&opened), NOTHING).await,
        Err(invalid("ACC_SES_TICKET_OWNER"))
    );
}

#[tokio::test]
async fn ses_2_6_an_altered_ticket_is_invalid_with_its_cause() {
    let Some(world) = world().await else { return };
    let opened = world.open(OpenSessionBody::default()).await.unwrap();
    let mut bytes = ticket(&opened).as_str().as_bytes().to_vec();
    let inside_signature = bytes.len() - 10;
    bytes[inside_signature] = if bytes[inside_signature] == b'A' {
        b'B'
    } else {
        b'A'
    };
    let altered = SessionTicket::try_from(String::from_utf8(bytes).unwrap()).unwrap();
    assert_eq!(
        pin(&world, &altered).await,
        Err(invalid("ACC_SES_TICKET_SIGNATURE"))
    );
}

#[tokio::test]
async fn ses_7_1_an_expired_ticket_is_expired() {
    let Some(world) = world().await else { return };
    let opened = world.open(OpenSessionBody::default()).await.unwrap();
    world.advance(9 * HOUR).await;
    assert_eq!(
        pin(&world, &ticket(&opened)).await,
        Err(refused(ErrorCode::SesExpired))
    );
}

#[tokio::test]
async fn ses_7_2_a_closed_ticket_is_invalid() {
    let Some(world) = world().await else { return };
    let opened = world.open(OpenSessionBody::default()).await.unwrap();
    let ticket = ticket(&opened);
    world
        .call(SessionOperation::Close, Some(&ticket))
        .await
        .unwrap();
    assert_eq!(
        pin(&world, &ticket).await,
        Err(invalid("ACC_SES_TICKET_CLOSED"))
    );
}

#[tokio::test]
async fn ses_7_3_without_a_recent_list_of_closed_sessions_a_ticket_is_unavailable() {
    let Some(world) = world().await else { return };
    let opened = world.open(OpenSessionBody::default()).await.unwrap();
    world.clock.advance(Duration::from_secs(61));
    assert_eq!(
        pin(&world, &ticket(&opened)).await,
        Err(refused(ErrorCode::SesUnavailable))
    );
}

#[tokio::test]
async fn ses_7_4_a_model_version_no_longer_registered_is_gone() {
    let Some(world) = world().await else { return };
    *world.models.0.lock().unwrap() = Some(UNREGISTERED.to_owned());
    let opened = world.open(OpenSessionBody::default()).await.unwrap();
    assert_eq!(
        pin(&world, &ticket(&opened)).await,
        Err(refused(ErrorCode::SesPinnedStateGone))
    );
}

#[tokio::test]
async fn ses_7_4_a_manifest_no_longer_in_the_catalog_is_gone_and_an_unreachable_one_is_not() {
    let Some(world) = world().await else { return };
    let opened = world.open(OpenSessionBody::default()).await.unwrap();
    let ticket = ticket(&opened);
    world.catalog.0.unreachable.store(true, Ordering::SeqCst);
    assert_eq!(
        pin(&world, &ticket).await,
        Err(refused(ErrorCode::SesUnavailable))
    );
    world.catalog.0.unreachable.store(false, Ordering::SeqCst);
    let key = offered_manifest_key(&world);
    world.catalog.0.objects.lock().unwrap().remove(&key);
    assert_eq!(
        pin(&world, &ticket).await,
        Err(refused(ErrorCode::SesPinnedStateGone))
    );
}

#[tokio::test]
async fn ses_7_4_the_model_is_checked_before_the_publication() {
    let Some(world) = world().await else { return };
    *world.models.0.lock().unwrap() = Some(UNREGISTERED.to_owned());
    let opened = world.open(OpenSessionBody::default()).await.unwrap();
    world.catalog.0.unreachable.store(true, Ordering::SeqCst);
    assert_eq!(
        pin(&world, &ticket(&opened)).await,
        Err(refused(ErrorCode::SesPinnedStateGone))
    );
}

#[tokio::test]
async fn ses_6_6_a_corrupt_adoption_entry_is_the_storage_code_not_gone() {
    let Some(world) = world().await else { return };
    let opened = world.open(OpenSessionBody::default()).await.unwrap();
    let id = world.catalog_publications.1.manifest_id.as_str();
    world.durable.0.put(
        &format!("adoptions/prod/{id}.json"),
        br#"{"adopted_at":"x"}"#,
    );
    let fresh = fresh_service(&world);
    assert_eq!(
        fresh
            .pin(&owner(), &ticket(&opened), NOTHING)
            .await
            .map_err(|refused| refused.refusal),
        Err(refused(ErrorCode::OpsStorageUnavailable))
    );
}

#[tokio::test]
async fn ses_7_4_a_manifest_that_is_not_the_adopted_one_is_not_gone() {
    let Some(world) = world().await else { return };
    let opened = world.open(OpenSessionBody::default()).await.unwrap();
    let key = offered_manifest_key(&world);
    world
        .catalog
        .0
        .objects
        .lock()
        .unwrap()
        .insert(key, b"{}".to_vec());
    assert_eq!(
        pin(&world, &ticket(&opened)).await,
        Err(refused(ErrorCode::SesUnavailable))
    );
}

#[tokio::test]
async fn ses_2_8_a_refusal_after_the_ticket_checks_carries_the_session_and_one_before_does_not() {
    let Some(world) = world().await else { return };
    let opened = world.open(OpenSessionBody::default()).await.unwrap();
    let zone = RequestedPin {
        time_zone: Some("UTC"),
        ..NOTHING
    };
    let conflict = world.service.pin(&owner(), &ticket(&opened), zone).await;
    assert_eq!(
        conflict.unwrap_err().session_id,
        Some(opened.session_id.clone())
    );
    let other = owner_of("corporate", "u-9999");
    let invalid = world.service.pin(&other, &ticket(&opened), NOTHING).await;
    assert_eq!(invalid.unwrap_err().session_id, None);
}

#[tokio::test]
async fn ses_7_4_a_manifest_id_without_an_adoption_entry_is_gone() {
    let Some(world) = world().await else { return };
    let opened = world.open(OpenSessionBody::default()).await.unwrap();
    let without_entries = service_over(&world, Shared::default());
    assert_eq!(
        without_entries
            .pin(&owner(), &ticket(&opened), NOTHING)
            .await
            .map_err(|refused| refused.refusal),
        Err(refused(ErrorCode::SesPinnedStateGone))
    );
}

#[tokio::test]
async fn ses_7_4_a_readable_until_that_has_passed_is_gone() {
    let Some(world) = world().await else { return };
    let opened = world.open(OpenSessionBody::default()).await.unwrap();
    let key = offered_manifest_key(&world);
    let bytes = world.catalog.0.objects.lock().unwrap()[&key].clone();
    let mut manifest: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
    // The clock of the tests is at 2026-11-30T12:00:00Z.
    manifest["readable_until"] = serde_json::json!("2026-11-30T12:00:00.000Z");
    let changed = serde_json::to_vec(&manifest).unwrap();
    world.catalog.0.objects.lock().unwrap().insert(key, changed);
    assert_eq!(
        pin(&world, &ticket(&opened)).await,
        Err(refused(ErrorCode::SesPinnedStateGone)),
        "at readable_until itself the version no longer exists"
    );
}
