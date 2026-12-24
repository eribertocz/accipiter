//! The pin of a query that presents a ticket (REC-5.1, SES-7.4): the ticket checked as on the
//! session routes, then the conflict with the request, then what the ticket pinned, read again.

use accipiter_contracts::codes::ErrorCode;
use accipiter_contracts::{SessionTicket, Uuid};
use accipiter_ports::{
    ActiveModel, AdoptionLookupError, Identity, ListedPublication, ManifestId, ModelRegistryError,
    ModelVersion, ObjectStore, PinRefusal, RequestedPin, SessionPin, SessionRefusal, UtcTimestamp,
    WorkStore,
};

use super::{SessionService, ticket_refusal};
use crate::tickets::{SessionKind, TicketClaims};

/// Nanoseconds in one second.
const NANOSECONDS: i128 = 1_000_000_000;

impl<D: ObjectStore, W: WorkStore> SessionService<D, W> {
    /// What `ticket` of `owner` pinned, for a query that asks `requested`.
    ///
    /// The ticket is checked in the order of SES-2.4, with its exact cause (SES-2.6); then a
    /// `reference_time` or `time_zone` of the request that differs from the ticket's, byte for
    /// byte, answers `ACC_REC_SESSION_CONFLICT` (REC-5.1); then a withdrawn publication answers
    /// `ACC_SES_PUBLICATION_WITHDRAWN` (SES-6.8); then the triggers of
    /// `ACC_SES_PINNED_STATE_GONE` of stage 4, in their order (SES-7.4): the model version is not
    /// in the registry, the `manifest_id` has no entry in the list of adoptions, the manifest or
    /// a catalog document it names does not exist, and `readable_until` has passed. A store
    /// that cannot be reached answers its own code, never gone.
    pub(super) async fn pin_query(
        &self,
        owner: &Identity,
        ticket: &SessionTicket,
        requested: RequestedPin<'_>,
    ) -> Result<SessionPin, PinRefusal> {
        let claims = self
            .tickets
            .validate(ticket, &owner.issuer_id, &owner.subject)
            .await
            .map_err(|rejection| PinRefusal::from(ticket_refusal(rejection)))?;
        self.pinned(claims, requested)
            .await
            .map_err(|(refusal, session_id)| PinRefusal {
                refusal,
                session_id: Some(session_id),
            })
    }

    /// What the valid ticket of `claims` pinned, for a query that asks `requested`: the conflict
    /// of REC-5.1, the withdrawal of SES-6.8, then the triggers of SES-7.4 of stage 4. A refusal
    /// carries the session.
    async fn pinned(
        &self,
        claims: TicketClaims,
        requested: RequestedPin<'_>,
    ) -> Result<SessionPin, (SessionRefusal, Uuid)> {
        let refused = |refusal| (refusal, claims.session_id.clone());
        if conflicts(&claims, requested) {
            return Err(refused(SessionRefusal::of(ErrorCode::RecSessionConflict)));
        }
        let pinned = ManifestId::new(&claims.manifest);
        self.refuse_withdrawn(pinned.as_ref()).map_err(refused)?;
        let gone = SessionRefusal::of(ErrorCode::SesPinnedStateGone);
        let model = self.pinned_model(&claims).await.map_err(refused)?;
        let model = model.ok_or_else(|| refused(gone))?;
        let listed = self.listed_publication(&claims).await.map_err(refused)?;
        let listed = listed.ok_or_else(|| refused(gone))?;
        if self.services.clock.now_utc() >= listed.readable_until() {
            return Err(refused(gone));
        }
        Ok(SessionPin {
            session_id: claims.session_id.clone(),
            model,
            publication: listed.publication().clone(),
            reference_time: claims.reference_time.clone(),
            time_zone: claims.time_zone.clone(),
            past: claims.kind == SessionKind::Past,
        })
    }

    /// The publication `claims` pinned, read again from the list of adoptions; `None` when it
    /// has no entry or the Mergus catalog answers that its manifest or a catalog document does
    /// not exist (SES-7.4).
    ///
    /// # Errors
    ///
    /// `ACC_OPS_STORAGE_UNAVAILABLE` when the durable place cannot be reached or the entry is
    /// corrupt (SES-6.6); `ACC_SES_UNAVAILABLE` when the Mergus catalog cannot be reached or a
    /// document it holds is not what was adopted.
    async fn listed_publication(
        &self,
        claims: &TicketClaims,
    ) -> Result<Option<ListedPublication>, SessionRefusal> {
        let Some(id) = ManifestId::new(&claims.manifest) else {
            return Ok(None);
        };
        match self.services.adoptions.by_manifest_id(&id).await {
            Ok(found) => Ok(found),
            Err(AdoptionLookupError::DocumentMissing) => Ok(None),
            Err(AdoptionLookupError::StorageUnavailable | AdoptionLookupError::EntryCorrupt) => {
                Err(SessionRefusal::of(ErrorCode::OpsStorageUnavailable))
            }
            Err(AdoptionLookupError::CatalogUnavailable | AdoptionLookupError::DocumentInvalid) => {
                Err(SessionRefusal::of(ErrorCode::SesUnavailable))
            }
        }
    }

    /// The model version `claims` pinned, with its content; `None` when the registry does not
    /// have it (SES-6.7, SES-7.4).
    ///
    /// # Errors
    ///
    /// The code of the durable place when the registry cannot be read.
    async fn pinned_model(
        &self,
        claims: &TicketClaims,
    ) -> Result<Option<ActiveModel>, SessionRefusal> {
        let Some(version) = ModelVersion::new(&claims.model) else {
            return Ok(None);
        };
        match self.services.versions.model_content(&version).await {
            Ok(content) => {
                let issued_at = i128::from(claims.issued_at) * NANOSECONDS;
                let issued_at = UtcTimestamp::from_unix_nanoseconds(issued_at);
                Ok(Some(ActiveModel::new(version, issued_at, content)))
            }
            Err(ModelRegistryError::NotFound) => Ok(None),
            Err(error) => Err(SessionRefusal::of(error.code())),
        }
    }
}

/// Whether `requested` carries a `reference_time` or a `time_zone` other than those of `claims`
/// (REC-5.1).
fn conflicts(claims: &TicketClaims, requested: RequestedPin<'_>) -> bool {
    let reference_time = requested
        .reference_time
        .is_some_and(|asked| asked.as_str() != claims.reference_time.as_str());
    let time_zone = requested
        .time_zone
        .is_some_and(|asked| asked != claims.time_zone);
    reference_time || time_zone
}
