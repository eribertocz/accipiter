//! The active model, as the request path and the door read it (ADM-3.5, ADM-3.10).

use std::fmt;

use accipiter_contracts::codes::ErrorCode;

use super::ModelVersion;
use crate::clock::UtcTimestamp;

/// The active model: its version and its complete content, as registered (ADM-3.1, ADM-3.5),
/// and the version active before it.
#[derive(Clone, PartialEq, Eq)]
pub struct ActiveModel {
    version: ModelVersion,
    activated_at: UtcTimestamp,
    content: Vec<u8>,
    previous: Option<ModelVersion>,
}

impl ActiveModel {
    /// The version `version`, activated at `activated_at`, with its registered `content`.
    #[must_use]
    pub const fn new(version: ModelVersion, activated_at: UtcTimestamp, content: Vec<u8>) -> Self {
        Self {
            version,
            activated_at,
            content,
            previous: None,
        }
    }

    /// The same model, active immediately after `previous`.
    #[must_use]
    pub fn with_previous(mut self, previous: Option<ModelVersion>) -> Self {
        self.previous = previous;
        self
    }

    /// The version active immediately before this one, if any was (DIS-8.3a).
    #[must_use]
    pub const fn previous(&self) -> Option<&ModelVersion> {
        self.previous.as_ref()
    }

    /// Its version.
    #[must_use]
    pub const fn version(&self) -> &ModelVersion {
        &self.version
    }

    /// When it was activated.
    #[must_use]
    pub const fn activated_at(&self) -> UtcTimestamp {
        self.activated_at
    }

    /// The model document, exactly as registered.
    #[must_use]
    pub fn content(&self) -> &[u8] {
        &self.content
    }
}

impl fmt::Debug for ActiveModel {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("ActiveModel")
            .field("version", &self.version)
            .field("activated_at", &self.activated_at)
            .field("size", &self.content.len())
            .field("previous", &self.previous)
            .finish()
    }
}

/// Whether a model is active: what the request path and the door read (ADM-3.10).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ActiveModelState {
    /// No version was ever activated: only the administration functions are served, and
    /// everything else answers `ACC_REC_NO_ACTIVE_MODEL` (ADM-3.10).
    None,
    /// This model is active.
    Active(ActiveModel),
}

impl ActiveModelState {
    /// The active model.
    ///
    /// # Errors
    ///
    /// [`ErrorCode::RecNoActiveModel`] when none is active (ADM-3.10).
    pub const fn require(&self) -> Result<&ActiveModel, ErrorCode> {
        match self {
            Self::None => Err(ErrorCode::RecNoActiveModel),
            Self::Active(model) => Ok(model),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn adm_3_10_without_an_active_model_the_state_is_none() {
        let code = ActiveModelState::None.require().unwrap_err();
        assert_eq!(code.text(), "ACC_REC_NO_ACTIVE_MODEL");
        assert_eq!(code.message(), "No model is active.");
    }

    #[test]
    fn adm_3_10_an_active_model_is_served_complete() {
        let version = ModelVersion::new(&"a".repeat(64)).unwrap();
        let state = ActiveModelState::Active(ActiveModel::new(
            version.clone(),
            UtcTimestamp::from_unix_nanoseconds(7),
            b"model".to_vec(),
        ));
        let model = state.require().unwrap();
        assert_eq!(model.version(), &version);
        assert_eq!(model.activated_at(), UtcTimestamp::from_unix_nanoseconds(7));
        assert_eq!(model.content(), b"model");
        assert!(!format!("{model:?}").contains("model\""));
    }
}
