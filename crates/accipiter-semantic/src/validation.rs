//! The validation of a model against the catalog state of a publication, in Menura's strict
//! mode (SES-6.2, SES-6.3).

use std::fmt;

use accipiter_ports::CatalogDocuments;
use menura_core::{LoadOptions, load};

/// The warnings Menura gives for a catalog state it ignores (ARC-5.2 and CAT-9 of Menura). Its
/// `WCAT-05`, a former contract name, comes with a state it admits.
const IGNORED_STATE_WARNINGS: [&str; 4] = ["WCAT-01", "WCAT-02", "WCAT-03", "WCAT-04"];

/// Why the model is not valid against the catalog state. It carries the Menura codes, never a
/// message, a name or a value of the documents (ENG-3.10).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ModelRejected {
    /// The model does not load against the catalog schema: the codes of Menura's errors.
    NotLoaded(Vec<String>),
    /// The catalog state is not valid for the model and the schema, so Menura ignores it: the
    /// codes of its warnings. In strict mode that warning is a failure (SES-6.3).
    InvalidState(Vec<String>),
}

impl fmt::Display for ModelRejected {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        let (what, codes) = match self {
            Self::NotLoaded(codes) => ("the model does not load", codes),
            Self::InvalidState(codes) => ("the catalog state is not valid", codes),
        };
        write!(formatter, "{what}: {}", codes.join(", "))
    }
}

impl std::error::Error for ModelRejected {}

/// Validates `model` against the catalog schema and state of `catalog` in Menura's strict mode
/// (SES-6.3): the model is loaded with both documents through Menura's public function, and any
/// invalid state is a failure, not a warning. A state Menura does not admit, with its warning
/// `WCAT-01` to `WCAT-04`, is the failure.
///
/// # Errors
///
/// [`ModelRejected::NotLoaded`] when Menura does not load the model;
/// [`ModelRejected::InvalidState`] when it does not admit the catalog state.
pub fn validate_model(model: &[u8], catalog: &CatalogDocuments) -> Result<(), ModelRejected> {
    let handle = load(
        model,
        catalog.schema(),
        Some(catalog.state()),
        &LoadOptions::default(),
    )
    .map_err(|document| {
        ModelRejected::NotLoaded(
            document
                .errors
                .into_iter()
                .map(|error| error.code)
                .collect(),
        )
    })?;
    let warnings: Vec<String> = handle
        .warnings()
        .filter(|warning| IGNORED_STATE_WARNINGS.contains(&warning.code.as_str()))
        .map(|warning| warning.code.clone())
        .collect();
    if handle.catalog_state().is_none() {
        return Err(ModelRejected::InvalidState(warnings));
    }
    Ok(())
}
