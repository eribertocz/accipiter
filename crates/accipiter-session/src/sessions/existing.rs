//! The functions of an existing session, read from its ticket (SES-5, SES-7.2): describe, news,
//! renew and close; and the check of the ticket of its summary (RCP-6.8a).

use accipiter_contracts::SessionTicket;
use accipiter_contracts::codes::ErrorCode;
use accipiter_contracts::documents::session::RenewSessionBody;
use accipiter_ports::{
    ActiveModelState, AdoptionLookupError, Identity, ListedPublication, ManifestId, ModelVersion,
    ObjectStore, PublicationState, SessionAnswer, SessionNews, SessionRefusal, SessionReply,
    WorkStore,
};

use super::open::{Opening, lookup_refusal};
use super::reply::{Described, changes, description, record};
use super::{SessionService, ticket_refusal};
use crate::tickets::{SessionKind, TicketClaims, ValidTicket};

/// What the ticket pinned, as it can be read now (SES-7.4).
enum PinnedState {
    /// The entry and the manifest of the publication exist.
    Readable(Box<ListedPublication>),
    /// The entry or the manifest does not exist.
    Gone,
}

impl<D: ObjectStore, W: WorkStore> SessionService<D, W> {
    /// The ticket of `owner`, accepted inside the window of SES-5.6 after its expiry.
    async fn presented(
        &self,
        owner: &Identity,
        ticket: &SessionTicket,
    ) -> Result<ValidTicket, SessionRefusal> {
        self.tickets
            .validate_expired_window(ticket, &owner.issuer_id, &owner.subject)
            .await
            .map_err(ticket_refusal)
    }

    /// As [`Self::presented`], for what needs the publication of the ticket: a withdrawn one is
    /// refused (SES-6.8).
    async fn usable(
        &self,
        owner: &Identity,
        ticket: &SessionTicket,
    ) -> Result<ValidTicket, SessionRefusal> {
        let presented = self.presented(owner, ticket).await?;
        let pinned = ManifestId::new(&presented.claims.manifest);
        self.refuse_withdrawn(pinned.as_ref())?;
        Ok(presented)
    }

    /// The publication `claims` pinned, read again from the list of adoptions.
    ///
    /// # Errors
    ///
    /// The code of the store that cannot be reached: `ACC_OPS_STORAGE_UNAVAILABLE` for the
    /// durable place, `ACC_SES_UNAVAILABLE` for the Mergus catalog (SES-7.4).
    async fn pinned_publication(
        &self,
        claims: &TicketClaims,
    ) -> Result<PinnedState, SessionRefusal> {
        let Some(id) = ManifestId::new(&claims.manifest) else {
            return Ok(PinnedState::Gone);
        };
        match self.services.adoptions.by_manifest_id(&id).await {
            Ok(Some(listed)) => Ok(PinnedState::Readable(Box::new(listed))),
            Ok(None)
            | Err(
                AdoptionLookupError::EntryCorrupt
                | AdoptionLookupError::DocumentMissing
                | AdoptionLookupError::DocumentInvalid,
            ) => Ok(PinnedState::Gone),
            Err(unreachable) => Err(lookup_refusal(unreachable)),
        }
    }

    /// Describes the session of `ticket` (SES-5.1, SES-5.7), changing nothing.
    pub(super) async fn describe(
        &self,
        owner: &Identity,
        ticket: &SessionTicket,
    ) -> Result<SessionAnswer, SessionRefusal> {
        let presented = self.usable(owner, ticket).await?;
        let PinnedState::Readable(listed) = self.pinned_publication(&presented.claims).await?
        else {
            return Err(SessionRefusal::of(ErrorCode::SesPinnedStateGone));
        };
        let described = Described {
            published_at: listed.entry().published_at().clone(),
            has_live_tables: listed.has_live_tables(),
        };
        let document = description(&presented.claims, &described, None, None)?;
        Ok(SessionAnswer {
            reply: SessionReply::Session(Box::new(document)),
            record: record(&presented.claims, None),
        })
    }

    /// The news of the session of `ticket` (SES-5.2), changing nothing: what a renewal would
    /// change, and whether the session is usable.
    pub(super) async fn news(
        &self,
        owner: &Identity,
        ticket: &SessionTicket,
    ) -> Result<SessionAnswer, SessionRefusal> {
        let presented = self.usable(owner, ticket).await?;
        let claims = &presented.claims;
        let changed = self.changes_now(claims).await?;
        let usable = !presented.expired && self.still_readable(claims).await?;
        Ok(SessionAnswer {
            reply: SessionReply::News(SessionNews {
                session_id: claims.session_id.clone(),
                changed,
                usable,
            }),
            record: record(claims, None),
        })
    }

    /// What a renewal now would change (SES-5.3).
    async fn changes_now(
        &self,
        claims: &TicketClaims,
    ) -> Result<Vec<accipiter_contracts::documents::session::SessionChange>, SessionRefusal> {
        let current = match self.services.publications.state() {
            PublicationState::Adopted(adopted) => Some(adopted.manifest_id().clone()),
            PublicationState::None => None,
        };
        let active = match self.active_model().await? {
            ActiveModelState::Active(model) => Some(model.version().clone()),
            ActiveModelState::None => None,
        };
        Ok(changes(
            claims,
            current.as_ref().map(ManifestId::as_str),
            active.as_ref().map(ModelVersion::as_str),
        ))
    }

    /// Whether what `claims` pinned can still be read (SES-7.4): the model version is in the
    /// registry, the publication has its entry and its manifest, and its `readable_until` has
    /// not passed.
    async fn still_readable(&self, claims: &TicketClaims) -> Result<bool, SessionRefusal> {
        let PinnedState::Readable(listed) = self.pinned_publication(claims).await? else {
            return Ok(false);
        };
        if self.services.clock.now_utc() >= listed.readable_until() {
            return Ok(false);
        }
        let Some(version) = ModelVersion::new(&claims.model) else {
            return Ok(false);
        };
        match self.services.versions.model_content(&version).await {
            Ok(_) => Ok(true),
            Err(accipiter_ports::ModelRegistryError::NotFound) => Ok(false),
            Err(error) => Err(SessionRefusal::of(error.code())),
        }
    }

    /// Renews the session of `ticket` (SES-5.3 to SES-5.6): a new current session with the
    /// most recent state, the same time zone and the default duration; the presented one stays
    /// valid.
    pub(super) async fn renew(
        &self,
        owner: &Identity,
        ticket: &SessionTicket,
        body: &RenewSessionBody,
    ) -> Result<SessionAnswer, SessionRefusal> {
        let presented = self.presented(owner, ticket).await?;
        let claims = &presented.claims;
        let state = self.active_model().await?;
        let model = state
            .require()
            .map_err(|_| SessionRefusal::of(ErrorCode::RecNoActiveModel))?;
        let publication = self.current_publication()?;
        let changed = changes(
            claims,
            Some(publication.manifest_id.as_str()),
            Some(model.version().as_str()),
        );
        let reference_time = match &body.reference_time {
            Some(requested) => requested.clone(),
            None => self.now_reference()?,
        };
        self.issue(Opening {
            owner,
            model,
            publication,
            reference_time,
            time_zone: claims.time_zone.clone(),
            kind: SessionKind::Current,
            duration_seconds: u64::from(self.settings.default_duration_seconds),
            changed: Some(changed),
            presented: Some(claims),
        })
        .await
    }

    /// Closes the session of `ticket` (SES-7.2): an expired ticket is not accepted (SES-5.6),
    /// and a closed one is invalid.
    pub(super) async fn close(
        &self,
        owner: &Identity,
        ticket: &SessionTicket,
    ) -> Result<SessionAnswer, SessionRefusal> {
        let claims = self
            .tickets
            .validate(ticket, &owner.issuer_id, &owner.subject)
            .await
            .map_err(ticket_refusal)?;
        self.tickets
            .close(&claims)
            .await
            .map_err(|error| SessionRefusal::of(error.code()))?;
        Ok(SessionAnswer {
            reply: SessionReply::Closed,
            record: record(&claims, None),
        })
    }

    /// Accepts the ticket of a summary (RCP-6.8a): a ticket that passes every check of SES-2.4,
    /// expiry included, since SES-5.6 accepts an expired ticket only for describe, news and
    /// renew. The core lists the receipts and signs the summary.
    pub(super) async fn summary(
        &self,
        owner: &Identity,
        ticket: &SessionTicket,
    ) -> Result<SessionAnswer, SessionRefusal> {
        let claims = self
            .tickets
            .validate(ticket, &owner.issuer_id, &owner.subject)
            .await
            .map_err(ticket_refusal)?;
        self.refuse_withdrawn(ManifestId::new(&claims.manifest).as_ref())?;
        Ok(SessionAnswer {
            reply: SessionReply::SummaryAccepted,
            record: record(&claims, None),
        })
    }
}
