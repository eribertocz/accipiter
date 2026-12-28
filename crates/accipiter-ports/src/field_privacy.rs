//! The interfaces that say which fields and metrics hold personal data (AUD-4.5 to AUD-4.9): for
//! the fields searched by value (DIS-9.2) and for the catalog (DIS-1.5a). `accipiter-semantic`
//! implements them with the calculation that masks the filters of the audit log.

use std::sync::Arc;

use crate::{
    ActiveModel, AdoptedPublication, CatalogDocuments, ModelRegistryError, ModelVersion, PortFuture,
};

/// Tells the fields that may be searched by value from those that never are (DIS-9.2).
pub trait FieldPrivacy: Send + Sync {
    /// For each of `references`, in its order, whether `model` has that field and it is
    /// determined over `publication` that it is not personal. A field that does not exist or
    /// cannot be determined is `false` (AUD-4.9).
    fn known_not_personal<'a>(
        &'a self,
        model: &'a ActiveModel,
        publication: &'a AdoptedPublication,
        references: &'a [String],
    ) -> PortFuture<'a, Vec<bool>>;
}

/// Which elements of one model, over the tables of one publication, hold personal data. An element
/// that the model does not have, or that cannot be determined, is personal (AUD-4.9).
pub trait PersonalMarks: Send + Sync {
    /// Whether the field `reference` is personal.
    fn is_personal_field(&self, reference: &str) -> bool;

    /// Whether the metric `reference` is personal.
    fn is_personal_metric(&self, reference: &str) -> bool;
}

/// Gives the marks that the catalog shows (DIS-1.5a).
pub trait ModelPrivacy: Send + Sync {
    /// The marks of the model `version`, read against the schema of `catalog` and over its
    /// personal columns.
    ///
    /// # Errors
    ///
    /// The failure of the registry, when the model is no longer loaded and cannot be read again.
    fn marks<'a>(
        &'a self,
        version: &'a ModelVersion,
        catalog: &'a CatalogDocuments,
    ) -> PortFuture<'a, Result<Arc<dyn PersonalMarks>, ModelRegistryError>>;
}
