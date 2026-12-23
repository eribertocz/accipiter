//! What the cache asks of the Mergus catalog, and what it tells about a withdrawal (CCH-6).

use std::fmt;

use super::DataVersion;
use crate::{ManifestId, MonotonicInstant, PortFuture};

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

    /// The versions the publication `manifest_id` introduced: those its manifest has and the
    /// manifest it names as the previous one does not, or all of its own when the catalog does
    /// not have that one (CCH-6.1). `None` when the catalog does not have its manifest.
    ///
    /// # Errors
    ///
    /// [`CatalogUnread`] when its manifest, or the one before it, cannot be read.
    fn introduced<'a>(
        &'a self,
        manifest_id: &'a ManifestId,
    ) -> PortFuture<'a, Result<Option<Vec<DataVersion>>, CatalogUnread>>;
}

/// A withdrawal the replica took note of (CCH-6.4).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Withdrawal {
    /// The publication withdrawn.
    pub manifest_id: ManifestId,
    /// The entries removed from the memory of the replica.
    pub removed: u64,
}

/// The publications with a marker, as one complete listing found them.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Markers {
    /// When the listing began: it has every marker written before.
    pub began: MonotonicInstant,
    /// The publications, each once.
    pub marked: Vec<ManifestId>,
}

/// What a replica does with the withdrawn publications after each read of the pointer (SES-6.8).
pub trait WithdrawalWatch: Send + Sync {
    /// Lists the publications with a marker; `None` when they cannot be listed.
    fn read_markers(&self) -> PortFuture<'_, Option<Markers>>;

    /// Applies `markers` to the cache (CCH-6.3): the withdrawals it took note of for the first
    /// time (CCH-6.4). When what one introduced cannot be read, the cache stops by itself once
    /// what it knows is too old (CCH-6.3a).
    fn withdraw<'a>(&'a self, markers: &'a Markers) -> PortFuture<'a, Vec<Withdrawal>>;
}

/// What a replica does with the purges, whether or not the Mergus catalog answers (CCH-7.4b).
pub trait PurgeWatch: Send + Sync {
    /// Reads the new marks and applies them. A failure is no answer: the cache stops by itself
    /// once what it knows is too old (CCH-7.3).
    fn read_purges(&self) -> PortFuture<'_, ()>;

    /// Gives back a bounded part of the memory of entries that were removed; whether some is left.
    fn tidy(&self) -> bool;
}
