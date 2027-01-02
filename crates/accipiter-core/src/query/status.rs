//! The status of a request and its cancellation, as any replica answers them from the work
//! place (API-6.1, API-6.2, API-6.4, ERR-1.7).

use std::time::Duration;

use accipiter_contracts::RequestId;
use accipiter_contracts::codes::ErrorCode;
use accipiter_contracts::documents::error::ErrorDocument;
use accipiter_ports::{
    CancelledBy, FoundStatus, Identity, Ownership, RequestOwner, RequestStatus, Scope, UtcTimestamp,
};

use super::{AdminReceived, QueryPath, RequestPlace, failures};

/// How long the status of a request is answered after it ends, unless the installation says
/// otherwise: 15 minutes **[Default]** (API-6.4).
pub const DEFAULT_STATUS_RETENTION: Duration = Duration::from_mins(15);

/// The answer to a cancellation (API-6.2).
#[derive(Debug, Clone, PartialEq)]
pub enum CancelAnswer {
    /// The request was queued or running: its cancellation mark is written, and this is its status.
    Requested(RequestStatus),
    /// The request had already ended: this is its final status, unchanged.
    AlreadyEnded(RequestStatus),
}

impl QueryPath {
    /// The same path, which answers for a request until `retention` after its end,
    /// `request_status_ttl_seconds` of the configuration (API-6.4).
    #[must_use]
    pub const fn with_status_retention(mut self, retention: Duration) -> Self {
        self.status_retention = retention;
        self
    }

    /// The status of the request `requested`, a `request_id` as the client wrote it, when
    /// `identity` made it; answering `reading`, the request that asks for it (API-6.1).
    ///
    /// # Errors
    ///
    /// `ACC_REC_REQUEST_NOT_FOUND`, with the same document, for an identifier that is not a
    /// `request_id`, an unknown request, a request of another identity and a status past its
    /// retention (ERR-1.7, API-6.4); the error of the store when it cannot be read.
    pub async fn request_status(
        &self,
        reading: RequestId,
        identity: &Identity,
        requested: &str,
    ) -> Result<RequestStatus, Box<ErrorDocument>> {
        let found = self.find_status(reading, identity, requested).await?;
        match found.ownership {
            Ownership::Owner => Ok(found.status),
            Ownership::Other => Err(not_found(reading)),
        }
    }

    /// Cancels the request that the target of `received` names, of `identity`, or of anyone when
    /// `identity` holds `accipiter:operate`: its cancellation mark is written for the replica that
    /// runs it (API-6.2), which records who cancelled it (REC-12.2). The answer comes with who
    /// cancels it. Cancelling a request of another user is a function of the lane `emergency`,
    /// which changes the `place` of `received`; one's own takes nothing more (LIM-2.7).
    ///
    /// # Errors
    ///
    /// As [`QueryPath::request_status`] and [`QueryPath::admit_emergency`], and the error of the
    /// store when the mark is not written.
    pub async fn cancel_request(
        &self,
        received: &AdminReceived,
        identity: &Identity,
        place: &RequestPlace,
    ) -> Result<(CancelledBy, CancelAnswer), Box<ErrorDocument>> {
        let reading = received.request_id;
        let requested = received.target.as_deref().unwrap_or_default();
        let found = self.find_status(reading, identity, requested).await?;
        let by = match found.ownership {
            Ownership::Owner => CancelledBy::Client,
            Ownership::Other if identity.scopes.contains(&Scope::Operate) => {
                self.admit_emergency(received, identity, place).await?;
                CancelledBy::Operator
            }
            Ownership::Other => return Err(not_found(reading)),
        };
        if found.status.state.ended_at().is_some() {
            return Ok((by, CancelAnswer::AlreadyEnded(found.status)));
        }
        self.components
            .statuses
            .mark_cancelled(found.status.request_id, by)
            .await
            .map_err(|error| Box::new(failures::code(error.code(), reading)))?;
        // A request of a batch that waits for its turn ends now.
        if self.cancel_waiting(found.status.request_id, by).await {
            let ended = self.find_status(reading, identity, requested).await?;
            return Ok((by, CancelAnswer::Requested(ended.status)));
        }
        Ok((by, CancelAnswer::Requested(found.status)))
    }

    /// The status of `requested` within its retention, read by `identity`.
    async fn find_status(
        &self,
        reading: RequestId,
        identity: &Identity,
        requested: &str,
    ) -> Result<FoundStatus, Box<ErrorDocument>> {
        let Ok(request_id) = RequestId::parse(requested) else {
            return Err(not_found(reading));
        };
        let found = self
            .components
            .statuses
            .read(request_id, &RequestOwner::of(identity))
            .await
            .map_err(|error| Box::new(failures::code(error.code(), reading)))?
            .ok_or_else(|| not_found(reading))?;
        match found.status.state.ended_at() {
            Some(ended) if self.is_past_retention(ended) => Err(not_found(reading)),
            _ => Ok(found),
        }
    }

    /// Whether a request that ended at `ended` is past its retention now (API-6.4).
    fn is_past_retention(&self, ended: UtcTimestamp) -> bool {
        let retention = i128::try_from(self.status_retention.as_nanos()).unwrap_or(i128::MAX);
        let now = self.components.clock.now_utc();
        let passed = now
            .unix_nanoseconds()
            .saturating_sub(ended.unix_nanoseconds());
        passed >= retention
    }
}

/// `ACC_REC_REQUEST_NOT_FOUND`, answering `reading`.
fn not_found(reading: RequestId) -> Box<ErrorDocument> {
    Box::new(failures::code(ErrorCode::RecRequestNotFound, reading))
}
