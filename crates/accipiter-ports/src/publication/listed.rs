//! The list of the publications Accipiter adopted, and their lookup (SES-4.1, SES-6.6).

use std::fmt;

use accipiter_contracts::Timestamp;

use super::{AdoptedPublication, ManifestId};
use crate::PortFuture;
use crate::clock::UtcTimestamp;

/// One entry of the list of adopted publications: which manifest, and when (SES-6.6).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AdoptionEntry {
    manifest_id: ManifestId,
    adopted_at: UtcTimestamp,
    published_at: Timestamp,
}

impl AdoptionEntry {
    /// The manifest `manifest_id`, published at `published_at`, first adopted at `adopted_at`.
    #[must_use]
    pub const fn new(
        manifest_id: ManifestId,
        adopted_at: UtcTimestamp,
        published_at: Timestamp,
    ) -> Self {
        Self {
            manifest_id,
            adopted_at,
            published_at,
        }
    }

    /// The identifier of the adopted manifest.
    #[must_use]
    pub const fn manifest_id(&self) -> &ManifestId {
        &self.manifest_id
    }

    /// When the first replica adopted it, to the microsecond.
    #[must_use]
    pub const fn adopted_at(&self) -> UtcTimestamp {
        self.adopted_at
    }

    /// The `published_at` of its manifest.
    #[must_use]
    pub const fn published_at(&self) -> &Timestamp {
        &self.published_at
    }
}

/// A publication found in the list, with its manifest and catalog documents read again from
/// the Mergus catalog (SES-6.6).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ListedPublication {
    entry: AdoptionEntry,
    publication: AdoptedPublication,
    readable_until: UtcTimestamp,
    has_live_tables: bool,
}

impl ListedPublication {
    /// The publication `publication` of the entry `entry`, readable until `readable_until`,
    /// with a live table or not (SES-5.1).
    #[must_use]
    pub const fn new(
        entry: AdoptionEntry,
        publication: AdoptedPublication,
        readable_until: UtcTimestamp,
        has_live_tables: bool,
    ) -> Self {
        Self {
            entry,
            publication,
            readable_until,
            has_live_tables,
        }
    }

    /// Its entry in the list.
    #[must_use]
    pub const fn entry(&self) -> &AdoptionEntry {
        &self.entry
    }

    /// The publication, with its catalog documents, as a request pins it.
    #[must_use]
    pub const fn publication(&self) -> &AdoptedPublication {
        &self.publication
    }

    /// The `readable_until` of its manifest (MG-REQ-0255, SES-3.7).
    #[must_use]
    pub const fn readable_until(&self) -> UtcTimestamp {
        self.readable_until
    }

    /// Whether a table of its manifest is a live table: `live = true` or no `data_token`
    /// (SES-5.1, RCP-2.3).
    #[must_use]
    pub const fn has_live_tables(&self) -> bool {
        self.has_live_tables
    }
}

/// Why a lookup in the list has no answer. A store that cannot be reached is told apart from
/// one that answers that something does not exist (SES-4.2, SES-7.4).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum AdoptionLookupError {
    /// The durable place, which holds the list, cannot be reached.
    StorageUnavailable,
    /// The Mergus catalog cannot be reached.
    CatalogUnavailable,
    /// An entry of the list is not the document of an adopted publication: it is corrupt
    /// (SES-6.6).
    EntryCorrupt,
    /// The Mergus catalog answers that the manifest, or a catalog document it names, does not
    /// exist (SES-7.4).
    DocumentMissing,
    /// The manifest, or a catalog document it names, exists but is not what was adopted.
    DocumentInvalid,
}

impl fmt::Display for AdoptionLookupError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(match self {
            Self::StorageUnavailable => "the adoption list cannot be reached",
            Self::CatalogUnavailable => "the Mergus catalog cannot be reached",
            Self::EntryCorrupt => "an entry of the adoption list is corrupt",
            Self::DocumentMissing => "a document of an adopted publication does not exist",
            Self::DocumentInvalid => "a document of an adopted publication is not what was adopted",
        })
    }
}

impl std::error::Error for AdoptionLookupError {}

/// The list of adopted publications, shared by every replica (SES-6.6), as a session in the
/// past looks it up (SES-4.1).
pub trait AdoptedPublications: Send + Sync {
    /// The publication of the entry of `manifest_id`, whether it is still the current one or
    /// was replaced since; `None` when it has no entry.
    ///
    /// # Errors
    ///
    /// [`AdoptionLookupError`] when the entry or its documents cannot be read.
    fn by_manifest_id<'a>(
        &'a self,
        manifest_id: &'a ManifestId,
    ) -> PortFuture<'a, Result<Option<ListedPublication>, AdoptionLookupError>>;

    /// The publication of the entry with the greatest `adopted_at` not later than `at`, and
    /// between equal ones the greatest `manifest_id` in byte order, among the entries listed at
    /// the moment of the lookup; `None` when `at` is earlier than every `adopted_at`.
    ///
    /// # Errors
    ///
    /// [`AdoptionLookupError`] when the list, an entry or the documents cannot be read.
    fn by_instant(
        &self,
        at: UtcTimestamp,
    ) -> PortFuture<'_, Result<Option<ListedPublication>, AdoptionLookupError>>;
}
