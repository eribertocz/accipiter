//! The two functions of the administrator over the cache: its usage and its purge (CCH-7, CCH-10).

use super::CachePartition;
use crate::{ManifestId, PortFuture};

/// What a purge covers (CCH-7.1).
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum PurgeRange {
    /// `all`: every entry.
    All,
    /// `table`: the entries with a version of the table of this `name` in the manifest, compared
    /// exactly (CCH-10.2).
    Table(String),
    /// `publication`: the entries with a version this publication introduced (CCH-6.1).
    Publication(ManifestId),
}

impl PurgeRange {
    /// Its name, as the function of the administrator and a mark write it.
    #[must_use]
    pub const fn name(&self) -> &'static str {
        match self {
            Self::All => "all",
            Self::Table(_) => "table",
            Self::Publication(_) => "publication",
        }
    }
}

/// A purge that was made: its mark is written, and the replica applied it (CCH-7.4b).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Purged {
    /// The number of its mark.
    pub mark: u64,
    /// The range applied, which is `all` when too many marks were written since the last one
    /// (CCH-7.4a).
    pub range: PurgeRange,
    /// The entries it removed from the memory of the replica.
    pub removed_here: u64,
    /// The seconds after which it took effect in every replica (CCH-7.4b).
    pub effective_everywhere_in_seconds: u64,
}

/// Why a purge was not made (CCH-10.3).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PurgeFailure {
    /// The Mergus catalog does not have the manifest of the publication.
    ManifestUnknown,
    /// The mark could not be written. The replica emptied its memory.
    Unavailable,
}

/// What the memory tier takes (CCH-10.1).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MemoryUsage {
    /// The entries.
    pub entries: u64,
    /// The bytes.
    pub bytes: u64,
    /// The cap in bytes.
    pub max_bytes: u64,
}

/// The usage of a cache that is on (CCH-10.1).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CacheUsage {
    /// The partition of the engine; `None` until the replica looked up a result.
    pub partition: Option<CachePartition>,
    /// The memory tier of the replica.
    pub memory: MemoryUsage,
    /// The number of the last mark known, 0 when there is none; `None` until the replica read
    /// the marks.
    pub last_mark: Option<u64>,
}

/// The cache, for the administrator.
pub trait CacheAdministration: Send + Sync {
    /// Its usage; `None` when it is off.
    fn usage(&self) -> Option<CacheUsage>;

    /// Writes the mark of a purge of `range` and applies it to this replica, also when the cache
    /// is off, because another replica may have it on (CCH-10.3).
    ///
    /// # Errors
    ///
    /// [`PurgeFailure`], with no mark written that the caller could rely on.
    fn purge<'a>(&'a self, range: &'a PurgeRange) -> PortFuture<'a, Result<Purged, PurgeFailure>>;
}
