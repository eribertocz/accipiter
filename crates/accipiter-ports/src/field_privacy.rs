//! The interface that says which fields are known not to hold personal data (DIS-9.2, AUD-4.5 to
//! AUD-4.9). `accipiter-semantic` implements it over the table of marks of the audit log.

use crate::{ActiveModel, AdoptedPublication, PortFuture};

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
