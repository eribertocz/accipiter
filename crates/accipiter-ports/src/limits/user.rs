//! Who the limits count: the user and the lane (LIM-4.1).

use crate::{Identity, IssuerId, Lane, Subject};

/// A user in a lane, as the limits count it (LIM-4.1).
///
/// It holds only the user (`issuer_id`, `subject`) and the lane: no role, attribute or scope
/// can change a limit decision (LIM-1.4).
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct LimitedUser {
    issuer_id: IssuerId,
    subject: Subject,
    lane: Lane,
}

impl LimitedUser {
    /// The user `issuer_id` and `subject` in `lane`.
    #[must_use]
    pub const fn new(issuer_id: IssuerId, subject: Subject, lane: Lane) -> Self {
        Self {
            issuer_id,
            subject,
            lane,
        }
    }

    /// The user of `identity` in its lane; everything else of the identity is left out
    /// (LIM-1.4).
    #[must_use]
    pub fn of(identity: &Identity) -> Self {
        Self::new(
            identity.issuer_id.clone(),
            identity.subject.clone(),
            identity.lane.clone(),
        )
    }

    /// The internal identifier of the issuer of the user.
    #[must_use]
    pub const fn issuer_id(&self) -> &IssuerId {
        &self.issuer_id
    }

    /// The subject of the user.
    #[must_use]
    pub const fn subject(&self) -> &Subject {
        &self.subject
    }

    /// The lane the user is counted in.
    #[must_use]
    pub const fn lane(&self) -> &Lane {
        &self.lane
    }
}
