//! What a place stores and returns: versions, conditional writes, objects and listings.

use std::fmt;

use super::ObjectKey;

/// The version of a stored object, for an "only if unchanged" write (OPS-2.3): its entity tag,
/// its version identifier, or both, as the store gives them.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Version {
    entity_tag: Option<String>,
    identifier: Option<String>,
}

impl Version {
    /// The version with the entity tag `entity_tag` and the version identifier `identifier`.
    #[must_use]
    pub const fn new(entity_tag: Option<String>, identifier: Option<String>) -> Self {
        Self {
            entity_tag,
            identifier,
        }
    }

    /// The entity tag.
    #[must_use]
    pub fn entity_tag(&self) -> Option<&str> {
        self.entity_tag.as_deref()
    }

    /// The version identifier.
    #[must_use]
    pub fn identifier(&self) -> Option<&str> {
        self.identifier.as_deref()
    }
}

/// The outcome of a conditional write (OPS-2.3).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ConditionalWrite {
    /// The object was written; this is its new version.
    Written(Version),
    /// The condition did not hold: the object exists ("only if absent") or changed ("only if
    /// unchanged"). Nothing was written.
    Rejected,
}

/// An object read from a place.
#[derive(Clone, PartialEq, Eq)]
pub struct StoredObject {
    /// The content.
    pub bytes: Vec<u8>,
    /// The version, for an "only if unchanged" write.
    pub version: Version,
}

impl fmt::Debug for StoredObject {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("StoredObject")
            .field("size", &self.bytes.len())
            .field("version", &self.version)
            .finish_non_exhaustive()
    }
}

/// One object of a listing.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ObjectEntry {
    /// The key.
    pub key: ObjectKey,
    /// The size in bytes.
    pub size: u64,
}
