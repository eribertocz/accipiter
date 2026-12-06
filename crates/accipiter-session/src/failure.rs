//! Why a publication is not adopted: the reason of the alarm `publication_rejected` (SES-6.2,
//! SES-6.4).

use std::fmt;

/// Why a publication was not adopted. The reason is a fixed text: it names the step that
/// failed and never carries a key, a document or a value read from the catalog (ENG-3.10).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum AdoptionFailure {
    /// No Mergus catalog is configured (`[mergus]`), so there is no pointer to read.
    NotConfigured,
    /// The Mergus catalog cannot be reached.
    CatalogUnavailable,
    /// The pointer `envs/<environment>/latest` does not exist.
    PointerMissing,
    /// The pointer is not the document of MG-REQ-0253.4.
    PointerInvalid,
    /// The manifest the pointer names does not exist.
    ManifestMissing,
    /// The manifest does not validate against the Mergus manifest contract, schema v1, or is
    /// not the manifest the pointer names.
    ManifestInvalid,
    /// A catalog document the manifest names does not exist.
    CatalogDocumentMissing,
    /// The active model is not valid against the catalog state, in Menura's strict mode
    /// (SES-6.3).
    ModelInvalid,
}

impl AdoptionFailure {
    /// The fixed reason of the alarm.
    #[must_use]
    pub const fn reason(self) -> &'static str {
        match self {
            Self::NotConfigured => "no Mergus catalog is configured",
            Self::CatalogUnavailable => "the Mergus catalog cannot be reached",
            Self::PointerMissing => "the pointer of the environment does not exist",
            Self::PointerInvalid => "the pointer of the environment is not valid",
            Self::ManifestMissing => "the manifest named by the pointer does not exist",
            Self::ManifestInvalid => "the manifest does not validate against its contract",
            Self::CatalogDocumentMissing => "a catalog document of the manifest does not exist",
            Self::ModelInvalid => "the active model is not valid against the catalog state",
        }
    }
}

impl fmt::Display for AdoptionFailure {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(self.reason())
    }
}

impl std::error::Error for AdoptionFailure {}
