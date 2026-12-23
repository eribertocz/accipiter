//! Why a publication is not adopted: the alarm it raises, `model_incompatible` or
//! `publication_rejected`, and its reason (SES-6.2, SES-6.4).

use std::fmt;

/// Why a publication was not adopted. The reason is a fixed text: it names the step that
/// failed and never carries a key, a document or a value read from the catalog (ENG-3.10).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum AdoptionFailure {
    /// The Mergus catalog cannot be reached.
    CatalogUnavailable,
    /// The publications with the marker of a withdrawn one cannot be listed (SES-6.8).
    MarkersUnread,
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
    /// The active model cannot be read from the model registry, so it cannot be validated.
    ActiveModelUnreadable,
    /// The active model is not valid against the catalog state, in Menura's strict mode
    /// (SES-6.3).
    ModelInvalid,
    /// The entry of the publication in the list of adoptions can be neither written nor read
    /// (SES-6.6).
    AdoptionListUnavailable,
}

/// The alarm `model_incompatible` (SES-6.4).
const MODEL_INCOMPATIBLE: &str = "model_incompatible";

/// The alarm `publication_rejected` (SES-6.4).
const PUBLICATION_REJECTED: &str = "publication_rejected";

impl AdoptionFailure {
    /// The fixed reason of the alarm.
    #[must_use]
    pub const fn reason(self) -> &'static str {
        match self {
            Self::CatalogUnavailable => "the Mergus catalog cannot be reached",
            Self::MarkersUnread => "the withdrawn publications cannot be listed",
            Self::PointerMissing => "the pointer of the environment does not exist",
            Self::PointerInvalid => "the pointer of the environment is not valid",
            Self::ManifestMissing => "the manifest named by the pointer does not exist",
            Self::ManifestInvalid => "the manifest does not validate against its contract",
            Self::CatalogDocumentMissing => "a catalog document of the manifest does not exist",
            Self::ActiveModelUnreadable => "the active model cannot be read",
            Self::ModelInvalid => "the active model is not valid against the catalog state",
            Self::AdoptionListUnavailable => "the adoption list can be neither written nor read",
        }
    }

    /// The one alarm the failed adoption raises (SES-6.4): `model_incompatible` when only the
    /// validation of the active model failed, `publication_rejected` otherwise.
    #[must_use]
    pub const fn alarm(self) -> &'static str {
        match self {
            Self::ModelInvalid => MODEL_INCOMPATIBLE,
            _ => PUBLICATION_REJECTED,
        }
    }
}

impl fmt::Display for AdoptionFailure {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(self.reason())
    }
}

impl std::error::Error for AdoptionFailure {}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ses_6_4_only_an_invalid_model_raises_model_incompatible() {
        let failures = [
            AdoptionFailure::CatalogUnavailable,
            AdoptionFailure::MarkersUnread,
            AdoptionFailure::PointerMissing,
            AdoptionFailure::PointerInvalid,
            AdoptionFailure::ManifestMissing,
            AdoptionFailure::ManifestInvalid,
            AdoptionFailure::CatalogDocumentMissing,
            AdoptionFailure::ActiveModelUnreadable,
            AdoptionFailure::AdoptionListUnavailable,
        ];
        for failure in failures {
            assert_eq!(failure.alarm(), "publication_rejected", "{failure}");
        }
        assert_eq!(AdoptionFailure::ModelInvalid.alarm(), "model_incompatible");
    }
}
