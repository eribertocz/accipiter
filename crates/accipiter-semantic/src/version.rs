//! The validation of a model to register and its version, the `model_hash` (ADM-3.1, ADM-3.2).

use accipiter_ports::{ModelRegistryError, ModelVersion};

use crate::validation::diagnostics;
use menura_core::{LoadOptions, dependencies, load, validate};

/// Validates `model` against the catalog schema `catalog_schema` with Menura's `validate` and
/// `load`, and gives its version: the `model_hash` of the loaded model (ADM-3.1, ADM-3.2,
/// decision 0082).
///
/// # Errors
///
/// [`ModelRegistryError::Invalid`], with Menura's error diagnostics, when the
/// model does not validate or does not load; [`ModelRegistryError::Corrupt`] if the hash Menura
/// gives is not a version.
pub(crate) fn model_version(
    model: &[u8],
    catalog_schema: &[u8],
) -> Result<ModelVersion, ModelRegistryError> {
    let options = LoadOptions::default();
    let report = validate(model, catalog_schema, &options);
    if !report.errors.is_empty() {
        return Err(ModelRegistryError::Invalid(diagnostics(report.errors)));
    }
    let handle = load(model, catalog_schema, None, &options)
        .map_err(|document| ModelRegistryError::Invalid(diagnostics(document.errors)))?;
    // The supported surface of Menura gives the hash only in its documents (CON-6.6 of Menura).
    let document = dependencies(&handle)
        .map_err(|document| ModelRegistryError::Invalid(diagnostics(document.errors)))?;
    ModelVersion::new(document.model_hash.as_str()).ok_or(ModelRegistryError::Corrupt)
}
