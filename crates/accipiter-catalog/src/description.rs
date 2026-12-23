//! The members of the description of a model (`menura.model_description`, DSC-2) that this crate
//! reads. Every other member is skipped.

use serde::Deserialize;

/// The description of a model for one identity: only what that identity may see (DSC-3.1).
#[derive(Deserialize)]
pub(crate) struct Description {
    /// `datasets`, in the order of the catalog (DSC-3.4).
    pub(crate) datasets: Vec<DescribedDataset>,
}

/// One dataset.
#[derive(Deserialize)]
pub(crate) struct DescribedDataset {
    /// `name`, normalized.
    pub(crate) name: String,
    /// `fields`.
    #[serde(default)]
    pub(crate) fields: Vec<DescribedField>,
}

/// One field.
#[derive(Deserialize)]
pub(crate) struct DescribedField {
    /// `reference`: the name of its dataset, a dot and its own name, both normalized.
    pub(crate) reference: String,
    /// `logical_type`.
    pub(crate) logical_type: LogicalType,
}

/// The logical type of a field.
#[derive(Deserialize)]
pub(crate) struct LogicalType {
    /// `kind`.
    pub(crate) kind: String,
}

impl Description {
    /// The description whose document is `bytes`; `None` when it does not have the form of
    /// DSC-2.
    pub(crate) fn read(bytes: &[u8]) -> Option<Self> {
        serde_json::from_slice(bytes).ok()
    }
}
