//! Opening a session, now or in the past (SES-3, SES-4), and the issue of the ticket of a new
//! session that opening and renewing share (SES-3.6, SES-3.7, SES-5.4).

use std::num::NonZeroU64;

use accipiter_contracts::codes::ErrorCode;
use accipiter_contracts::documents::session::{OpenSessionBody, PastPublication, SessionChange};
use accipiter_contracts::{NonEmptyText, Timestamp};
use accipiter_ports::{
    ActiveModel, ActiveModelState, AdoptionLookupError, CatalogDocuments, Identity,
    ListedPublication, ManifestId, ObjectStore, SessionAnswer, SessionRefusal, SessionReply,
    UtcTimestamp, WorkStore,
};

use super::SessionService;
use super::instant::{default_reference, from_seconds, instant, whole_seconds};
use super::reply::{Described, description, record};
use crate::publications::Publications;
use crate::tickets::{SessionDescription, SessionKind, TicketClaims};

const NANOSECONDS_PER_SECOND: i128 = 1_000_000_000;

/// The publication a new session pins, with what its description states.
#[derive(Debug, Clone)]
pub(super) struct PinnedPublication {
    pub(super) manifest_id: ManifestId,
    pub(super) published_at: Timestamp,
    pub(super) readable_until: UtcTimestamp,
    pub(super) has_live_tables: bool,
    pub(super) catalog: CatalogDocuments,
}

/// The refusal of a lookup that could not reach a store: the code of that store (SES-4.2,
/// SES-7.4).
pub(super) const fn lookup_refusal(error: AdoptionLookupError) -> SessionRefusal {
    SessionRefusal::of(match error {
        AdoptionLookupError::StorageUnavailable => ErrorCode::OpsStorageUnavailable,
        AdoptionLookupError::CatalogUnavailable
        | AdoptionLookupError::EntryCorrupt
        | AdoptionLookupError::DocumentMissing
        | AdoptionLookupError::DocumentInvalid => ErrorCode::SesUnavailable,
    })
}

impl PinnedPublication {
    /// The publication that `publications` offers now; `None` when it offers none. All of it comes
    /// from one read, so an adoption at the same time never mixes two (SES-3.2, SES-6.5).
    fn offered(publications: &Publications) -> Option<Self> {
        let offered = publications.offered()?;
        Some(Self {
            has_live_tables: offered.has_live_tables(),
            manifest_id: offered.manifest_id,
            published_at: offered.published_at,
            readable_until: offered.readable_until,
            catalog: offered.catalog,
        })
    }

    /// The publication of an entry of the list of adoptions.
    pub(super) fn listed(listed: &ListedPublication) -> Self {
        Self {
            manifest_id: listed.publication().manifest_id().clone(),
            published_at: listed.entry().published_at().clone(),
            readable_until: listed.readable_until(),
            has_live_tables: listed.has_live_tables(),
            catalog: listed.publication().catalog().clone(),
        }
    }
}

/// What a new session pins and how long it is asked to last.
pub(super) struct Opening<'a> {
    pub(super) owner: &'a Identity,
    pub(super) model: &'a ActiveModel,
    pub(super) publication: PinnedPublication,
    pub(super) reference_time: Timestamp,
    pub(super) time_zone: String,
    pub(super) kind: SessionKind,
    pub(super) duration_seconds: u64,
    pub(super) changed: Option<Vec<SessionChange>>,
    pub(super) presented: Option<&'a TicketClaims>,
}

impl<D: ObjectStore, W: WorkStore> SessionService<D, W> {
    /// Opens a session for `owner` with the body `body`, with the checks in the order of
    /// SES-3.11: the time zone, the active model and the publication, the compatibility of the
    /// model in the past, then the limit of the expiry.
    pub(super) async fn open(
        &self,
        owner: &Identity,
        body: &OpenSessionBody,
    ) -> Result<SessionAnswer, SessionRefusal> {
        let time_zone = self.time_zone(body.time_zone.as_ref()).await?;
        let state = self.active_model().await?;
        let model = state
            .require()
            .map_err(|_| SessionRefusal::of(ErrorCode::RecNoActiveModel))?;
        let (publication, kind, default_time) = match &body.past {
            None => {
                let publication = self.current_publication()?;
                (publication, SessionKind::Current, None)
            }
            Some(past) => {
                let (publication, default_time) = self.past_publication(past).await?;
                if !self
                    .services
                    .compatibility
                    .is_compatible(model.content(), &publication.catalog)
                {
                    return Err(SessionRefusal::of(ErrorCode::SesModelIncompatible));
                }
                (publication, SessionKind::Past, Some(default_time))
            }
        };
        let reference_time = match (&body.reference_time, default_time) {
            (Some(requested), _) => requested.clone(),
            (None, Some(default_time)) => default_time,
            (None, None) => self.now_reference()?,
        };
        let duration_seconds = body.duration_seconds.map_or(
            u64::from(self.settings.default_duration_seconds),
            NonZeroU64::get,
        );
        self.issue(Opening {
            owner,
            model,
            publication,
            reference_time,
            time_zone,
            kind,
            duration_seconds,
            changed: None,
            presented: None,
        })
        .await
    }

    /// The time zone of a new session (SES-3.3, SES-3.4): the requested one if the deployment
    /// allows it and the list has it, otherwise the business time zone. Until the list is read,
    /// opening answers `ACC_SES_UNAVAILABLE`.
    async fn time_zone(&self, requested: Option<&NonEmptyText>) -> Result<String, SessionRefusal> {
        if requested.is_some() && !self.settings.allow_client_time_zone {
            return Err(SessionRefusal::of(ErrorCode::SesTimeZoneNotAllowed));
        }
        let names = self.time_zone_names().await?;
        match requested {
            None => Ok(self.settings.business_time_zone.clone()),
            Some(name) if names.contains(name.as_str()) => Ok(name.as_str().to_owned()),
            Some(_) => Err(SessionRefusal::of(ErrorCode::SesTimeZoneUnknown)),
        }
    }

    /// The active model, or none.
    pub(super) async fn active_model(&self) -> Result<ActiveModelState, SessionRefusal> {
        self.services
            .models
            .active_model()
            .await
            .map_err(|error| SessionRefusal::of(error.code()))
    }

    /// The publication offered now (SES-3.2), or `ACC_REC_NO_DATA_PUBLICATION` (REC-5.3).
    pub(super) fn current_publication(&self) -> Result<PinnedPublication, SessionRefusal> {
        PinnedPublication::offered(&self.services.publications)
            .ok_or(SessionRefusal::of(ErrorCode::RecNoDataPublication))
    }

    /// The publication of a session in the past, from the list of adoptions (SES-4.1, SES-4.2),
    /// with its default `reference_time` (SES-3.5): the `published_at` of the manifest, or the
    /// text of `at`. A withdrawn one is refused (SES-6.8).
    async fn past_publication(
        &self,
        past: &PastPublication,
    ) -> Result<(PinnedPublication, Timestamp), SessionRefusal> {
        let adoptions = &self.services.adoptions;
        let not_available = || SessionRefusal::of(ErrorCode::SesPublicationNotAvailable);
        let found = match past {
            PastPublication::ManifestId(text) => match ManifestId::new(text.as_str()) {
                Some(id) => {
                    self.refuse_withdrawn(Some(&id))?;
                    adoptions.by_manifest_id(&id).await
                }
                None => Ok(None),
            },
            PastPublication::At(at) => {
                let at_instant = instant(at).ok_or_else(not_available)?;
                adoptions.by_instant(at_instant).await
            }
        };
        let listed = match found {
            Ok(Some(listed)) => listed,
            Ok(None)
            | Err(
                AdoptionLookupError::EntryCorrupt
                | AdoptionLookupError::DocumentMissing
                | AdoptionLookupError::DocumentInvalid,
            ) => return Err(not_available()),
            Err(unreachable) => return Err(lookup_refusal(unreachable)),
        };
        let publication = PinnedPublication::listed(&listed);
        self.refuse_withdrawn(Some(&publication.manifest_id))?;
        let default_time = match past {
            PastPublication::ManifestId(_) => publication.published_at.clone(),
            PastPublication::At(at) => at.clone(),
        };
        Ok((publication, default_time))
    }

    /// The instant of the clock as a default `reference_time` (SES-3.5).
    pub(super) fn now_reference(&self) -> Result<Timestamp, SessionRefusal> {
        default_reference(self.services.clock.now_utc())
            .ok_or(SessionRefusal::of(ErrorCode::Internal))
    }

    /// Issues the ticket of `opening` and answers its description (SES-3.6 to SES-3.8): the
    /// duration is reduced to `max_duration_seconds`, then to `readable_until` minus the margin,
    /// and the description says so with `expiry_shortened`.
    pub(super) async fn issue(
        &self,
        opening: Opening<'_>,
    ) -> Result<SessionAnswer, SessionRefusal> {
        let now = self.services.clock.now_utc();
        let (expires_at, expiry_shortened) = self.expiry(
            now,
            opening.duration_seconds,
            opening.publication.readable_until,
        )?;
        let session = SessionDescription {
            issuer_id: opening.owner.issuer_id.clone(),
            subject: opening.owner.subject.clone(),
            model: opening.model.version().as_str().to_owned(),
            manifest: opening.publication.manifest_id.as_str().to_owned(),
            reference_time: opening.reference_time,
            time_zone: opening.time_zone,
            kind: opening.kind,
            issued_at: whole_seconds(now),
            expires_at,
            expiry_shortened,
        };
        let issued = self
            .tickets
            .issue(&session)
            .await
            .map_err(|error| SessionRefusal::of(error.code()))?;
        let described = Described {
            published_at: opening.publication.published_at,
            has_live_tables: opening.publication.has_live_tables,
        };
        let document = description(
            &issued.claims,
            &described,
            Some(issued.ticket),
            opening.changed,
        )?;
        Ok(SessionAnswer {
            reply: SessionReply::Session(Box::new(document)),
            record: record(&issued.claims, opening.presented),
        })
    }

    /// The expiry of a session opened at `now` for `duration_seconds` over a publication
    /// readable until `readable_until`, and whether it was shortened (SES-3.6, SES-3.7).
    ///
    /// # Errors
    ///
    /// `ACC_SES_PUBLICATION_NOT_AVAILABLE` when the margin before `readable_until` has passed.
    fn expiry(
        &self,
        now: UtcTimestamp,
        duration_seconds: u64,
        readable_until: UtcTimestamp,
    ) -> Result<(i64, bool), SessionRefusal> {
        let not_available = SessionRefusal::of(ErrorCode::SesPublicationNotAvailable);
        let issued_at = whole_seconds(now);
        let maximum = u64::from(self.settings.max_duration_seconds);
        let mut shortened = duration_seconds > maximum;
        let duration = i64::try_from(duration_seconds.min(maximum)).unwrap_or(i64::MAX);
        let mut expires_at = issued_at.saturating_add(duration);
        let margin = i128::from(self.settings.expiry_margin_seconds) * NANOSECONDS_PER_SECOND;
        let limit = UtcTimestamp::from_unix_nanoseconds(readable_until.unix_nanoseconds() - margin);
        if now >= limit {
            return Err(not_available);
        }
        if limit < from_seconds(expires_at) {
            expires_at = whole_seconds(limit);
            shortened = true;
        }
        if expires_at <= issued_at {
            return Err(not_available);
        }
        Ok((expires_at, shortened))
    }
}

#[cfg(test)]
mod tests {
    use accipiter_ports::{PublishedTable, UtcTimestamp};

    use super::*;
    use crate::publications::tests::publication;

    const ADOPTED: UtcTimestamp = UtcTimestamp::from_unix_nanoseconds(7_000);

    /// The publication adopted while a session opens: all that a pin holds differs from the first.
    fn adopt_second(publications: &Publications) {
        let mut second = publication('b');
        second.catalog = CatalogDocuments::new(b"next schema".to_vec(), b"next state".to_vec());
        second.published_at = "2026-11-29T06:00:00Z".to_owned().try_into().unwrap();
        second.readable_until = UtcTimestamp::from_unix_nanoseconds(9_000);
        let [name, kind, path] = ["shop.visits", "test", "/data/test"].map(str::to_owned);
        second.tables = vec![PublishedTable::live(name, kind, path)];
        publications.adopt(second, ADOPTED);
    }

    #[test]
    fn ses_3_2_an_adoption_while_a_session_opens_never_mixes_two_publications() {
        let publications = Publications::new();
        publications.adopt(publication('a'), ADOPTED);
        *publications.after_next_read.lock().unwrap() = Some(adopt_second);
        for (digit, state, published_at, readable_until, has_live_tables) in [
            (
                "a",
                b"state".as_slice(),
                "2026-11-28T06:00:00Z",
                7_000,
                false,
            ),
            ("b", b"next state", "2026-11-29T06:00:00Z", 9_000, true),
        ] {
            let pinned = PinnedPublication::offered(&publications).unwrap();
            assert_eq!(pinned.manifest_id.as_str(), digit.repeat(32));
            assert_eq!(pinned.catalog.state(), state);
            assert_eq!(pinned.published_at.as_str(), published_at);
            assert_eq!(pinned.readable_until.unix_nanoseconds(), readable_until);
            assert_eq!(pinned.has_live_tables, has_live_tables);
        }
    }
}
