//! What the registry shows of a version: its entry (ADM-3.3).

use super::{Administrator, ModelVersion};
use crate::clock::UtcTimestamp;

/// The status of a registered version (ADM-3.3).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ModelStatus {
    /// Registered and never active.
    Registered,
    /// The active version.
    Active,
    /// Was active and is not now (decision 0082).
    Previous,
    /// Withdrawn (ADM-3.8, SES-6.9). Nothing sets it in 0.3.0.
    Withdrawn,
}

impl ModelStatus {
    /// The status as ADM-3.3 writes it.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Registered => "registered",
            Self::Active => "active",
            Self::Previous => "previous",
            Self::Withdrawn => "withdrawn",
        }
    }
}

/// One period in which a version was active (ADM-3.3).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Activation {
    /// When it was activated.
    pub activated_at: UtcTimestamp,
    /// Who activated it.
    pub activated_by: Administrator,
    /// When another version was activated, or `None` while it is still active.
    pub deactivated_at: Option<UtcTimestamp>,
}

/// The entry of a registered version (ADM-3.3).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ModelEntry {
    /// The version: the `model_hash`.
    pub version: ModelVersion,
    /// The informative label, if the administrator gave one (ADM-3.2).
    pub label: Option<String>,
    /// When it was registered.
    pub registered_at: UtcTimestamp,
    /// Who registered it.
    pub registered_by: Administrator,
    /// Its status.
    pub status: ModelStatus,
    /// Who proposes it for activation, if anyone (ADM-3.4).
    pub proposed_by: Option<Administrator>,
    /// Who approved the proposal, if anyone (ADM-3.4).
    pub approved_by: Option<Administrator>,
    /// Its activations, oldest first.
    pub activations: Vec<Activation>,
}

/// The outcome of a registration (ADM-3.1, ADM-3.2).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Registration {
    /// The content was registered now: the door answers 201.
    Created(ModelEntry),
    /// The same content was already registered, with this entry: the door answers 200.
    AlreadyRegistered(ModelEntry),
}

impl Registration {
    /// The entry of the version, whether it was registered now or before.
    #[must_use]
    pub const fn entry(&self) -> &ModelEntry {
        match self {
            Self::Created(entry) | Self::AlreadyRegistered(entry) => entry,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn adm_3_3_each_status_has_its_text() {
        let texts = [
            ModelStatus::Registered,
            ModelStatus::Active,
            ModelStatus::Previous,
            ModelStatus::Withdrawn,
        ]
        .map(ModelStatus::as_str);
        assert_eq!(texts, ["registered", "active", "previous", "withdrawn"]);
    }
}
