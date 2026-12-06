//! The failures of the model registry (ADM-3). They carry codes and the diagnostics of Menura,
//! never a model or a value (ENG-3.10).

use std::fmt;

use accipiter_contracts::codes::ErrorCode;

use crate::storage::StoreError;

/// One diagnostic of Menura on a model: its code and its English message (ADM-3.1). The message
/// names an element of the model, which only an administrator sees; it never holds a value.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ModelDiagnostic {
    /// The Menura code.
    pub code: String,
    /// The Menura message.
    pub message: String,
}

/// A failure of a [`ModelRegistry`](super::ModelRegistry) operation.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ModelRegistryError {
    /// `ACC_ADM_MODEL_INVALID`: the model does not validate; Menura's diagnostics (ADM-3.1).
    Invalid(Vec<ModelDiagnostic>),
    /// `ACC_ADM_MODEL_NOT_FOUND`: the version is not registered (ADM-3).
    NotFound,
    /// `ACC_REC_NO_DATA_PUBLICATION`: no publication is adopted, so there is nothing to validate
    /// against (ADM-3.4, decision 0082).
    NoDataPublication,
    /// `ACC_ADM_MODEL_INCOMPATIBLE`: the version is not valid against the adopted publication in
    /// strict mode; Menura's diagnostics (ADM-3.4, SES-6.3).
    Incompatible(Vec<ModelDiagnostic>),
    /// `ACC_ADM_MODEL_NOT_PROPOSED`: an approval without a proposal (ADM-3.4).
    NotProposed,
    /// `ACC_ADM_SECOND_APPROVER_REQUIRED`: the approver is the proposer, or the activation lacks
    /// the approval the configuration requires (ADM-3.4).
    SecondApproverRequired,
    /// `ACC_ADM_MODEL_ACTIVATION_CONFLICT`: another change of the active model or of the same
    /// entry happened at the same time; nothing was changed (ADM-3.5, decision 0082).
    ActivationConflict,
    /// The durable place failed: its own code (OPS-2).
    Storage(StoreError),
    /// `ACC_INTERNAL`: an object of the registry cannot be read back.
    Corrupt,
}

impl ModelRegistryError {
    /// The code of the registry for this failure.
    #[must_use]
    pub const fn code(&self) -> ErrorCode {
        match self {
            Self::Invalid(_) => ErrorCode::AdmModelInvalid,
            Self::NotFound => ErrorCode::AdmModelNotFound,
            Self::NoDataPublication => ErrorCode::RecNoDataPublication,
            Self::Incompatible(_) => ErrorCode::AdmModelIncompatible,
            Self::NotProposed => ErrorCode::AdmModelNotProposed,
            Self::SecondApproverRequired => ErrorCode::AdmSecondApproverRequired,
            Self::ActivationConflict => ErrorCode::AdmModelActivationConflict,
            Self::Storage(error) => error.code(),
            Self::Corrupt => ErrorCode::Internal,
        }
    }

    /// The diagnostics of Menura of an invalid or incompatible model; none for any other
    /// failure (ADM-3.1, ADM-3.4).
    #[must_use]
    pub fn diagnostics(&self) -> &[ModelDiagnostic] {
        match self {
            Self::Invalid(diagnostics) | Self::Incompatible(diagnostics) => diagnostics,
            _ => &[],
        }
    }
}

impl From<StoreError> for ModelRegistryError {
    fn from(error: StoreError) -> Self {
        Self::Storage(error)
    }
}

impl fmt::Display for ModelRegistryError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(self.code().message())
    }
}

impl std::error::Error for ModelRegistryError {}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn adm_3_1_an_invalid_model_carries_its_diagnostics() {
        let diagnostic = ModelDiagnostic {
            code: "E0-READ-01".to_owned(),
            message: "The model is not valid YAML.".to_owned(),
        };
        let invalid = ModelRegistryError::Invalid(vec![diagnostic.clone()]);
        assert_eq!(invalid.diagnostics(), std::slice::from_ref(&diagnostic));
        let incompatible = ModelRegistryError::Incompatible(vec![diagnostic.clone()]);
        assert_eq!(incompatible.diagnostics(), [diagnostic]);
        assert_eq!(ModelRegistryError::NotFound.diagnostics(), []);
    }

    #[test]
    fn adm_3_4_each_failure_has_its_code() {
        let cases = [
            (ModelRegistryError::Invalid(vec![]), "ACC_ADM_MODEL_INVALID"),
            (ModelRegistryError::NotFound, "ACC_ADM_MODEL_NOT_FOUND"),
            (
                ModelRegistryError::NoDataPublication,
                "ACC_REC_NO_DATA_PUBLICATION",
            ),
            (
                ModelRegistryError::Incompatible(vec![]),
                "ACC_ADM_MODEL_INCOMPATIBLE",
            ),
            (
                ModelRegistryError::NotProposed,
                "ACC_ADM_MODEL_NOT_PROPOSED",
            ),
            (
                ModelRegistryError::SecondApproverRequired,
                "ACC_ADM_SECOND_APPROVER_REQUIRED",
            ),
            (
                ModelRegistryError::ActivationConflict,
                "ACC_ADM_MODEL_ACTIVATION_CONFLICT",
            ),
            (
                ModelRegistryError::Storage(StoreError::Unavailable),
                "ACC_OPS_STORAGE_UNAVAILABLE",
            ),
            (ModelRegistryError::Corrupt, "ACC_INTERNAL"),
        ];
        for (error, text) in cases {
            assert_eq!(error.code().text(), text);
            assert_eq!(error.to_string(), error.code().message());
        }
    }
}
