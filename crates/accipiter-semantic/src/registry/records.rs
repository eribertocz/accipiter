//! The objects the registry writes in the durable place, as JSON (the layout is in
//! [`super::layout`]). They are internal: no contract reads them.

use accipiter_ports::UtcTimestamp;
use accipiter_ports::{Administrator, IssuerId, ModelRegistryError, ModelVersion, Subject};
use serde::{Deserialize, Serialize};

/// An administrator as stored: issuer and subject apart, for IDN-2.5.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct StoredAdministrator {
    issuer_id: String,
    subject: String,
}

impl StoredAdministrator {
    pub(crate) fn of(administrator: &Administrator) -> Self {
        Self {
            issuer_id: administrator.issuer_id().as_str().to_owned(),
            subject: administrator.subject().as_str().to_owned(),
        }
    }

    pub(crate) fn administrator(&self) -> Result<Administrator, ModelRegistryError> {
        let issuer_id =
            IssuerId::new(self.issuer_id.clone()).map_err(|_| ModelRegistryError::Corrupt)?;
        let subject =
            Subject::new(self.subject.clone()).map_err(|_| ModelRegistryError::Corrupt)?;
        Ok(Administrator::new(issuer_id, subject))
    }
}

/// The registration of a version: written once, "only if absent", never changed.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct RegistrationRecord {
    pub(crate) label: Option<String>,
    pub(crate) registered_at: i128,
    pub(crate) registered_by: StoredAdministrator,
}

/// The proposal of a version and its approval (ADM-3.4). `activation_count` is the number of
/// activations when it was proposed: an activation of any version makes it stale, except for
/// the version that activation made active (decision 0082).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct ProposalRecord {
    pub(crate) activation_count: usize,
    pub(crate) proposed_by: StoredAdministrator,
    pub(crate) approved_by: Option<StoredAdministrator>,
}

/// One activation of the history.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct ActivationRecord {
    pub(crate) version: String,
    pub(crate) activated_at: i128,
    pub(crate) activated_by: StoredAdministrator,
}

impl ActivationRecord {
    pub(crate) fn version(&self) -> Result<ModelVersion, ModelRegistryError> {
        ModelVersion::new(&self.version).ok_or(ModelRegistryError::Corrupt)
    }

    pub(crate) const fn activated_at(&self) -> UtcTimestamp {
        UtcTimestamp::from_unix_nanoseconds(self.activated_at)
    }
}

/// The active-model pointer: every activation, oldest first; the last one is active (ADM-3.5).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct PointerRecord {
    pub(crate) activations: Vec<ActivationRecord>,
}

impl PointerRecord {
    /// The active activation, if any version was ever activated.
    pub(crate) fn current(&self) -> Option<&ActivationRecord> {
        self.activations.last()
    }

    /// The version active immediately before the active one, if any was (DIS-8.3a).
    pub(crate) fn previous(&self) -> Result<Option<ModelVersion>, ModelRegistryError> {
        let previous = self.activations.iter().rev().nth(1);
        previous.map(ActivationRecord::version).transpose()
    }
}

/// The JSON of `record`.
pub(crate) fn encode<T: Serialize>(record: &T) -> Result<Vec<u8>, ModelRegistryError> {
    serde_json::to_vec(record).map_err(|_| ModelRegistryError::Corrupt)
}

/// The record in `bytes`.
pub(crate) fn decode<T: for<'de> Deserialize<'de>>(bytes: &[u8]) -> Result<T, ModelRegistryError> {
    serde_json::from_slice(bytes).map_err(|_| ModelRegistryError::Corrupt)
}
