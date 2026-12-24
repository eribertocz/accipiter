//! Stage 4 of a data request: pin (REC-5). With a session ticket, what the ticket pinned, read
//! through the session component once the ticket is checked (REC-5.1, SES-2.4, SES-7.4);
//! without one, the active model and the publication offered at that instant (REC-5.2).

use accipiter_contracts::codes::ErrorCode;
use accipiter_contracts::documents::error::ErrorDocument;
use accipiter_contracts::documents::request::Request;
use accipiter_contracts::{RequestId, SessionTicket, Uuid};
use accipiter_ports::{
    ActiveModel, ActiveModelState, AdoptedPublication, Identity, RequestContext, RequestedPin,
    SessionPin, UtcTimestamp,
};

use super::records::PinnedFacts;
use super::refusal::Refusal;
use super::{DataComponents, DiscoverPin, Received, failures};

/// What stage 4 pinned: the model and the publication the request reads, with their facts.
#[derive(Clone)]
pub(super) struct Pin {
    /// The model the question is compiled against.
    pub(super) model: ActiveModel,
    /// The publication, with its manifest facts.
    pub(super) publication: AdoptedPublication,
    /// What the audit log and the receipt state.
    pub(super) facts: PinnedFacts,
}

/// Stage 4 of `request` of `identity`, received at `received_at`.
///
/// # Errors
///
/// The refusal of the session component for a ticket, with its exact cause (SES-2.6);
/// `ACC_REC_NO_ACTIVE_MODEL` or `ACC_REC_NO_DATA_PUBLICATION` without one (REC-5.3).
pub(super) async fn pin(
    components: &DataComponents,
    identity: &Identity,
    request: &Request,
    received: &Received,
    context: &mut RequestContext,
) -> Result<Pin, Refusal> {
    let request_id = received.request_id;
    match &request.session {
        Some(ticket) => {
            let pinned = pin_session(components, identity, request, ticket, request_id).await;
            context.session_id = match &pinned {
                Ok(pin) => pin.facts.session_id.clone(),
                Err((_, session_id)) => session_id.clone(),
            };
            pinned.map_err(|(refusal, _)| refusal)
        }
        None => pin_current(components, request, received.received_at, request_id).await,
    }
}

/// The pin of the ticket `ticket` (REC-5.1): the ticket's model, publication, reference time
/// and time zone, never a more recent state. A refusal carries the session of a ticket that
/// passed its checks (SES-2.8).
async fn pin_session(
    components: &DataComponents,
    identity: &Identity,
    request: &Request,
    ticket: &SessionTicket,
    request_id: RequestId,
) -> Result<Pin, (Refusal, Option<Uuid>)> {
    let requested = RequestedPin {
        reference_time: request.reference_time.as_ref(),
        time_zone: request
            .time_zone
            .as_ref()
            .map(accipiter_contracts::NonEmptyText::as_str),
    };
    let pinned = ticket_pin(components, identity, ticket, requested, request_id).await?;
    let pin = Pin {
        facts: session_facts(&pinned),
        model: pinned.model,
        publication: pinned.publication,
    };
    let session_id = pin.facts.session_id.clone();
    with_manifest(pin, request_id).map_err(|refusal| (refusal, session_id))
}

/// What the audit log and the receipts state of a request over the session `pinned`.
pub(super) fn session_facts(pinned: &SessionPin) -> PinnedFacts {
    PinnedFacts {
        session_id: Some(pinned.session_id.clone()),
        past_session: pinned.past,
        model: pinned.model.version().clone(),
        manifest_id: pinned.publication.manifest_id().clone(),
        reference_time: pinned.reference_time.as_str().to_owned(),
        time_zone: pinned.time_zone.clone(),
    }
}

/// What `ticket`, presented by `identity` with a request that asks `requested`, pinned. A
/// refusal carries the session of a ticket that passed its checks (SES-2.8).
pub(super) async fn ticket_pin(
    components: &DataComponents,
    identity: &Identity,
    ticket: &SessionTicket,
    requested: RequestedPin<'_>,
    request_id: RequestId,
) -> Result<SessionPin, (Refusal, Option<Uuid>)> {
    components
        .sessions
        .pin(identity, ticket, requested)
        .await
        .map_err(|refused| {
            let refusal = refused.refusal;
            let refusal = Refusal::exactly(refusal.code, refusal.exact, request_id);
            (refusal, refused.session_id)
        })
}

/// The active model now (REC-5.2).
///
/// # Errors
///
/// `ACC_REC_NO_ACTIVE_MODEL` without one (REC-5.3); the code of the registry when it cannot be
/// read.
pub(super) async fn active_model(
    components: &DataComponents,
    request_id: RequestId,
) -> Result<ActiveModel, Box<ErrorDocument>> {
    model_offered(components, request_id)
        .await?
        .ok_or_else(|| Box::new(failures::code(ErrorCode::RecNoActiveModel, request_id)))
}

/// The active model now, if there is one.
///
/// # Errors
///
/// The code of the registry when it cannot be read.
pub(super) async fn model_offered(
    components: &DataComponents,
    request_id: RequestId,
) -> Result<Option<ActiveModel>, Box<ErrorDocument>> {
    match components.models.active_model().await {
        Ok(ActiveModelState::Active(model)) => Ok(Some(model)),
        Ok(ActiveModelState::None) => Ok(None),
        Err(error) => Err(Box::new(failures::code(error.code(), request_id))),
    }
}

/// The pin of a request without a ticket (REC-5.2): the active model and the publication
/// offered now, the time zone and the reference time of the request or their defaults
/// (REC-2.6, REC-2.7).
async fn pin_current(
    components: &DataComponents,
    request: &Request,
    received_at: UtcTimestamp,
    request_id: RequestId,
) -> Result<Pin, Refusal> {
    let model = active_model(components, request_id).await?;
    let state = components.publication.current();
    let publication = state
        .require()
        .map_err(|code| failures::code(code, request_id))?
        .clone();
    let mut pin = current_pin(components, model, publication, received_at);
    if let Some(zone) = &request.time_zone {
        zone.as_str().clone_into(&mut pin.facts.time_zone);
    }
    if let Some(time) = &request.reference_time {
        time.as_str().clone_into(&mut pin.facts.reference_time);
    }
    with_manifest(pin, request_id)
}

/// `model` and `publication`, with the default time zone and reference time of a request
/// received at `received_at` (REC-2.6, REC-2.7).
fn current_pin(
    components: &DataComponents,
    model: ActiveModel,
    publication: AdoptedPublication,
    received_at: UtcTimestamp,
) -> Pin {
    let facts = PinnedFacts {
        session_id: None,
        past_session: false,
        model: model.version().clone(),
        manifest_id: publication.manifest_id().clone(),
        time_zone: components.business_time_zone.clone(),
        reference_time: received_at.rfc3339_microseconds(),
    };
    Pin {
        model,
        publication,
        facts,
    }
}

/// What a discover function received at `received_at` pinned, `pinned`, for the queries it runs
/// over it (DIS-9.4a).
///
/// # Errors
///
/// `ACC_REC_NO_ACTIVE_MODEL` or `ACC_REC_NO_DATA_PUBLICATION` without one (REC-5.3).
pub(super) fn pin_for_queries(
    components: &DataComponents,
    pinned: &DiscoverPin,
    received_at: UtcTimestamp,
    request_id: RequestId,
) -> Result<Pin, Refusal> {
    let (model, publication) = (pinned.active()?.clone(), pinned.adopted()?.clone());
    let mut pin = current_pin(components, model, publication, received_at);
    if let Some(facts) = &pinned.session {
        pin.facts.clone_from(facts);
    }
    with_manifest(pin, request_id)
}

/// `pin`, whose publication carries the facts of its manifest, which the executor and the
/// receipt read (RCP-2.3); a publication adopted without them is an unexpected failure.
fn with_manifest(pin: Pin, request_id: RequestId) -> Result<Pin, Refusal> {
    if pin.publication.manifest().is_none() {
        return Err(failures::code(ErrorCode::Internal, request_id).into());
    }
    Ok(pin)
}
