//! What a withdrawn publication refuses to the sessions that pin it (SES-6.8), against stores in
//! memory, test implementations of the ports and the example manifests Mergus publishes
//! (TST-3.5).

#![cfg(test)]

mod common;

use accipiter_contracts::codes::ErrorCode;
use accipiter_contracts::documents::session::{
    OpenSessionBody, PastPublication, RenewSessionBody, SessionChange,
};
use accipiter_ports::{
    ManifestId, RequestedPin, SessionOperation, SessionPin, SessionRefusal, SessionReply, Sessions,
};
use common::world::*;

const NOTHING: RequestedPin<'static> = RequestedPin {
    reference_time: None,
    time_zone: None,
};

async fn pin(
    world: &World,
    ticket: &accipiter_contracts::SessionTicket,
    requested: RequestedPin<'_>,
) -> Result<SessionPin, SessionRefusal> {
    let pinned = world.service.pin(&owner(), ticket, requested).await;
    pinned.map_err(|refused| refused.refusal)
}

/// A session in the past over the publication `past`.
fn over(past: PastPublication) -> OpenSessionBody {
    OpenSessionBody {
        past: Some(past),
        ..OpenSessionBody::default()
    }
}

fn ids(world: &World) -> [ManifestId; 2] {
    let (first, second) = &world.catalog_publications;
    [first.manifest_id.clone(), second.manifest_id.clone()]
}

// Covers: behavior/session/publications.md#3
#[tokio::test]
async fn ses_6_8_a_ticket_that_pins_a_withdrawn_publication_only_renews_and_closes() {
    let Some(world) = world().await else { return };
    let [first, _] = ids(&world);
    let past = || over(PastPublication::ManifestId(text(first.as_str())));
    let opened = ticket(&world.open(past()).await.unwrap());
    let current = ticket(&world.open(OpenSessionBody::default()).await.unwrap());
    assert!(pin(&world, &opened, NOTHING).await.is_ok());
    world.publications.withdraw(std::slice::from_ref(&first));
    let withdrawn = refused(ErrorCode::SesPublicationWithdrawn);
    assert_eq!(pin(&world, &opened, NOTHING).await, Err(withdrawn));
    let conflict = RequestedPin {
        time_zone: Some("UTC"),
        ..NOTHING
    };
    let conflicts = refused(ErrorCode::RecSessionConflict);
    assert_eq!(pin(&world, &opened, conflict).await, Err(conflicts));
    for operation in [
        SessionOperation::Describe,
        SessionOperation::News,
        SessionOperation::Summary,
    ] {
        assert_eq!(
            world.call(operation.clone(), Some(&opened)).await,
            Err(withdrawn),
            "{operation:?}"
        );
        assert!(world.call(operation, Some(&current)).await.is_ok());
    }
    assert!(pin(&world, &current, NOTHING).await.is_ok());
    let renew = SessionOperation::Renew(RenewSessionBody::default());
    let renewed = world.call(renew, Some(&opened)).await.unwrap();
    let renewed = session(renewed.reply);
    assert_eq!(
        renewed.changed.as_ref().unwrap().items(),
        [SessionChange::Data]
    );
    assert!(pin(&world, &ticket(&renewed), NOTHING).await.is_ok());
    let closed = world.call(SessionOperation::Close, Some(&opened)).await;
    assert_eq!(closed.unwrap().reply, SessionReply::Closed);
}

#[tokio::test]
async fn ses_6_8_a_session_in_the_past_over_a_withdrawn_publication_does_not_open() {
    let Some(world) = world().await else { return };
    let [first, _] = ids(&world);
    let at = instant("2100-01-01T00:00:00Z");
    assert!(
        world
            .open(over(PastPublication::At(at.clone())))
            .await
            .is_ok()
    );
    world.publications.withdraw(&ids(&world));
    let withdrawn = refused(ErrorCode::SesPublicationWithdrawn);
    for past in [
        PastPublication::ManifestId(text(first.as_str())),
        PastPublication::At(at),
    ] {
        assert_eq!(world.open(over(past)).await, Err(withdrawn));
    }
}

#[tokio::test]
async fn ses_6_8_without_a_publication_offered_nothing_opens_nor_renews() {
    let Some(world) = world().await else { return };
    let opened = ticket(&world.open(OpenSessionBody::default()).await.unwrap());
    let [_, offered] = ids(&world);
    world.publications.withdraw(&[offered]);
    let nothing = refused(ErrorCode::RecNoDataPublication);
    assert_eq!(world.open(OpenSessionBody::default()).await, Err(nothing));
    let renew = SessionOperation::Renew(RenewSessionBody::default());
    assert_eq!(world.call(renew, Some(&opened)).await, Err(nothing));
}

#[tokio::test]
async fn ses_6_8_a_withdrawn_publication_whose_manifest_is_gone_is_withdrawn() {
    let Some(world) = world().await else { return };
    let opened = ticket(&world.open(OpenSessionBody::default()).await.unwrap());
    let [_, offered] = ids(&world);
    let key = format!("manifests/{}.json", offered.as_str());
    world.catalog.0.objects.lock().unwrap().remove(&key);
    world.publications.withdraw(&[offered]);
    let withdrawn = refused(ErrorCode::SesPublicationWithdrawn);
    assert_eq!(pin(&world, &opened, NOTHING).await, Err(withdrawn));
}
