//! What a session route answers and records: the `accipiter.session` description of a session
//! (SES-3.8, SES-5.1), and what its end record carries (AUD-2.5).

use accipiter_contracts::codes::ErrorCode;
use accipiter_contracts::documents::session::{
    Session, SessionChange, SessionContract, SessionKind as ContractKind,
};
use accipiter_contracts::{NonEmptyText, SessionTicket, Timestamp, UniqueItems};
use accipiter_ports::{Pinned, SessionRecord, SessionRefusal};
use serde_json::Map;

use super::instant::whole_seconds_text;
use crate::tickets::{SessionKind, TicketClaims};

/// What the description of a session states besides its claims.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Described {
    /// The `published_at` of its publication.
    pub(super) published_at: Timestamp,
    /// Whether its publication has a live table (SES-5.1).
    pub(super) has_live_tables: bool,
}

/// The internal failure of a description that cannot be written.
const fn internal() -> SessionRefusal {
    SessionRefusal::of(ErrorCode::Internal)
}

/// The text `text` as a non-empty text.
fn non_empty(text: &str) -> Result<NonEmptyText, SessionRefusal> {
    NonEmptyText::try_from(text.to_owned()).map_err(|_| internal())
}

/// The description of the session of `claims` (SES-5.1), with its ticket when it was opened or
/// renewed and what changed when it was renewed (SES-3.8, SES-5.3).
pub(super) fn description(
    claims: &TicketClaims,
    described: &Described,
    ticket: Option<SessionTicket>,
    changed: Option<Vec<SessionChange>>,
) -> Result<Session, SessionRefusal> {
    let changed = changed
        .map(UniqueItems::try_from)
        .transpose()
        .map_err(|_| internal())?;
    Ok(Session {
        contract: SessionContract,
        contract_version: Session::written_version(),
        session_id: claims.session_id.clone(),
        kind: match claims.kind {
            SessionKind::Current => ContractKind::Current,
            SessionKind::Past => ContractKind::Past,
        },
        model: non_empty(&claims.model)?,
        manifest_id: non_empty(&claims.manifest)?,
        published_at: described.published_at.clone(),
        reference_time: claims.reference_time.clone(),
        time_zone: non_empty(&claims.time_zone)?,
        expires_at: whole_seconds_text(claims.expires_at).ok_or_else(internal)?,
        expiry_shortened: claims.expiry_shortened,
        has_live_tables: described.has_live_tables,
        ticket,
        changed,
        additional: Map::new(),
    })
}

/// What the end record of a request about the session of `claims` carries (AUD-2.5).
pub(super) fn record(claims: &TicketClaims, presented: Option<&TicketClaims>) -> SessionRecord {
    SessionRecord {
        session_id: claims.session_id.clone(),
        pinned: Pinned {
            model: claims.model.clone(),
            manifest_id: claims.manifest.clone(),
            reference_time: claims.reference_time.as_str().to_owned(),
            time_zone: claims.time_zone.clone(),
        },
        presented: presented.map(|presented| presented.session_id.clone()),
    }
}

/// What a renewal at this instant would change, `data` then `model` (SES-5.3): `data` when the
/// current publication is not the pinned one, `model` when the active model version is not.
pub(super) fn changes(
    claims: &TicketClaims,
    current_manifest: Option<&str>,
    active_model: Option<&str>,
) -> Vec<SessionChange> {
    let mut changed = Vec::new();
    if current_manifest.is_some_and(|manifest| manifest != claims.manifest) {
        changed.push(SessionChange::Data);
    }
    if active_model.is_some_and(|model| model != claims.model) {
        changed.push(SessionChange::Model);
    }
    changed
}
