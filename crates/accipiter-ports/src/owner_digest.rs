//! The digest that stands for a user in what the replicas share (OPS-2.14).

use crate::{IssuerId, Subject};

/// Gives the owner digest of a user, so that a component writes no identity in clear
/// (OPS-2.14, LIM-4.4a).
pub trait OwnerDigests: Send + Sync {
    /// The digest of the user `subject` of `issuer_id`, in its keyed form: the same on every
    /// replica of the installation.
    fn owner_digest(&self, issuer_id: &IssuerId, subject: &Subject) -> String;
}
