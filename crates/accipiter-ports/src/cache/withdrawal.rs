//! What the cache asks of the Mergus catalog, and what it tells about a withdrawal (CCH-6).

use std::fmt;

use super::DataVersion;
use crate::{ManifestId, PortFuture, UtcTimestamp};

/// The versions a publication introduced: those its manifest has and the manifest it names as the
/// previous one does not (CCH-6.1).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IntroducedVersions {
    /// The versions.
    pub versions: Vec<DataVersion>,
    /// The end of the rollback window of the publication (CCH-6.3a).
    pub readable_until: UtcTimestamp,
}

/// The catalog did not answer, or holds something that cannot be read.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CatalogUnread;

impl fmt::Display for CatalogUnread {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("the catalog of publications cannot be read")
    }
}

impl std::error::Error for CatalogUnread {}

/// The publications of the environment of the replica, as the cache reads them.
pub trait PublicationVersions: Send + Sync {
    /// The publications marked as withdrawn, each once (SES-6.8).
    ///
    /// # Errors
    ///
    /// [`CatalogUnread`] when the markers cannot be listed.
    fn withdrawn(&self) -> PortFuture<'_, Result<Vec<ManifestId>, CatalogUnread>>;

    /// What the publication `manifest_id` introduced; `None` when the catalog does not have its
    /// manifest.
    ///
    /// # Errors
    ///
    /// [`CatalogUnread`] when its manifest, or the one before it, cannot be read.
    fn introduced<'a>(
        &'a self,
        manifest_id: &'a ManifestId,
    ) -> PortFuture<'a, Result<Option<IntroducedVersions>, CatalogUnread>>;
}

/// A withdrawal the replica took note of (CCH-6.4).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Withdrawal {
    /// The publication withdrawn.
    pub manifest_id: ManifestId,
    /// The entries removed from the memory of the replica.
    pub removed: u64,
}

/// What a replica does with its cache before each read of the pointer.
pub trait WithdrawalWatch: Send + Sync {
    /// Reads the withdrawn publications and the new marks, and applies them (CCH-6.3, CCH-7.4b).
    /// It gives the withdrawals seen for the first time. A failure is no answer: the cache stops
    /// by itself once what it knows is too old (CCH-6.3a).
    fn refresh(&self) -> PortFuture<'_, Vec<Withdrawal>>;

    /// Gives back a bounded part of the memory of entries that were removed; whether some is left.
    fn tidy(&self) -> bool;
}
