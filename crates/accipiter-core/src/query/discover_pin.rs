//! What a discover function works on (REC-5.2, DIS-2.6).

use accipiter_contracts::codes::ErrorCode;
use accipiter_contracts::documents::error::ErrorDocument;
use accipiter_contracts::{RequestId, Uuid};
use accipiter_ports::{ActiveModel, AdoptedPublication, PublicationState};

use super::failures;
use super::records::PinnedFacts;

/// What a discover function works on, pinned until the request ends (REC-5.2, DIS-2.6).
#[derive(Debug, Clone)]
pub struct DiscoverPin {
    /// The session of the ticket, if the request presented one.
    pub session_id: Option<Uuid>,
    /// The model of the ticket, or the active model; `None` only without an active model, for a
    /// function that answers without one.
    pub model: Option<ActiveModel>,
    /// The publication of the ticket, or the one offered at that instant. The path does not
    /// require one: a function that needs it asks for [`DiscoverPin::adopted`] (DIS-1.8).
    pub publication: PublicationState,
    /// What the ticket pinned, if the request presented one.
    pub(super) session: Option<PinnedFacts>,
    pub(super) request_id: RequestId,
}

impl DiscoverPin {
    /// The pinned model, for a function that needs one.
    ///
    /// # Errors
    ///
    /// The document of `ACC_REC_NO_ACTIVE_MODEL` without one (REC-5.3).
    pub fn active(&self) -> Result<&ActiveModel, Box<ErrorDocument>> {
        self.model
            .as_ref()
            .ok_or_else(|| self.refused(ErrorCode::RecNoActiveModel))
    }

    /// The adopted publication, for a function that needs one (DIS-1.8).
    ///
    /// # Errors
    ///
    /// The document of `ACC_REC_NO_DATA_PUBLICATION` without one (REC-5.3).
    pub fn adopted(&self) -> Result<&AdoptedPublication, Box<ErrorDocument>> {
        self.publication
            .require()
            .map_err(|code| self.refused(code))
    }

    fn refused(&self, code: ErrorCode) -> Box<ErrorDocument> {
        Box::new(failures::code(code, self.request_id))
    }
}
