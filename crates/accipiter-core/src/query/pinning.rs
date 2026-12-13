//! Stage 4 of a data request: pin (REC-5). With a session ticket, what the ticket pinned, read
//! through the session component once the ticket is checked (REC-5.1, SES-2.4, SES-7.4);
//! without one, the active model and the publication offered at that instant (REC-5.2).

use accipiter_contracts::codes::ErrorCode;
use accipiter_contracts::documents::request::Request;
use accipiter_contracts::{RequestId, SessionTicket};
use accipiter_ports::{
    ActiveModel, AdoptedPublication, Identity, RequestedPin, SessionPin, UtcTimestamp,
};

use super::admission::Refusal;
use super::records::PinnedFacts;
use super::{DataComponents, failures};

/// What stage 4 pinned: the model and the publication the request reads, with their facts.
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
    received_at: UtcTimestamp,
    request_id: RequestId,
) -> Result<Pin, Refusal> {
    match &request.session {
        Some(ticket) => pin_session(components, identity, request, ticket, request_id).await,
        None => pin_current(components, request, received_at, request_id).await,
    }
}

/// The pin of the ticket `ticket` (REC-5.1): the ticket's model, publication, reference time
/// and time zone, never a more recent state.
async fn pin_session(
    components: &DataComponents,
    identity: &Identity,
    request: &Request,
    ticket: &SessionTicket,
    request_id: RequestId,
) -> Result<Pin, Refusal> {
    let requested = RequestedPin {
        reference_time: request.reference_time.as_ref(),
        time_zone: request
            .time_zone
            .as_ref()
            .map(accipiter_contracts::NonEmptyText::as_str),
    };
    let SessionPin {
        session_id,
        model,
        publication,
        reference_time,
        time_zone,
        past,
    } = components
        .sessions
        .pin(identity, ticket, requested)
        .await
        .map_err(|refusal| Refusal::exactly(refusal.code, refusal.exact, request_id))?;
    let facts = PinnedFacts {
        session_id: Some(session_id),
        past_session: past,
        model: model.version().clone(),
        manifest_id: publication.manifest_id().clone(),
        reference_time: reference_time.as_str().to_owned(),
        time_zone,
    };
    with_manifest(
        Pin {
            model,
            publication,
            facts,
        },
        request_id,
    )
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
    let models = components
        .models
        .active_model()
        .await
        .map_err(|error| failures::code(error.code(), request_id))?;
    let model = models
        .require()
        .map_err(|code| failures::code(code, request_id))?
        .clone();
    let state = components.publication.current();
    let publication = state
        .require()
        .map_err(|code| failures::code(code, request_id))?
        .clone();
    let facts = PinnedFacts {
        session_id: None,
        past_session: false,
        model: model.version().clone(),
        manifest_id: publication.manifest_id().clone(),
        time_zone: request.time_zone.as_ref().map_or_else(
            || components.business_time_zone.clone(),
            |zone| zone.as_str().to_owned(),
        ),
        reference_time: request.reference_time.as_ref().map_or_else(
            || received_at.rfc3339_microseconds(),
            |time| time.as_str().to_owned(),
        ),
    };
    with_manifest(
        Pin {
            model,
            publication,
            facts,
        },
        request_id,
    )
}

/// `pin`, whose publication carries the facts of its manifest, which the executor and the
/// receipt read (RCP-2.3); a publication adopted without them is an unexpected failure.
fn with_manifest(pin: Pin, request_id: RequestId) -> Result<Pin, Refusal> {
    if pin.publication.manifest().is_none() {
        return Err(failures::code(ErrorCode::Internal, request_id).into());
    }
    Ok(pin)
}
