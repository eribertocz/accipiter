//! What the discover functions make of the model description and the manifest (DIS): the catalog
//! of a user, presented as `accipiter.catalog` (DIS-2), one element of it and what can be combined
//! (DIS-3), what changed between two models (DIS-8.2), the question "values of a field" asks the
//! compiler (DIS-5, [`FieldQuestions`]) and the freshness of the datasets of a user (DIS-6,
//! [`ManifestFreshness`]); and what the two searches need: the comparison of texts
//! ([`ValueText`]), the count of the use that orders equal matches ([`Usage`], DIS-4.4) and the
//! fields searchable by value ([`ValueFields`], DIS-9.2).
//!
//! What is made of a description is pure over what the core hands it: no I/O and no clock. Nothing
//! outside the description is known here, so no answer can tell that something else exists
//! (DIS-1.2), and an unauthorized reference is the same as one that does not exist (DIS-1.3a).
//!
//! ```
//! use accipiter_catalog::LanguagePreference;
//!
//! let preference = LanguagePreference::parse("de-CH, fr;q=0.5");
//! assert_eq!(preference.choose(&["de", "fr"]), Some("de"));
//! assert_eq!(preference.choose(&["en", "fr"]), Some("fr"));
//! assert_eq!(preference.choose(&["en"]), None);
//! ```

#![forbid(unsafe_code)]

mod combinable;
mod comparison;
mod cursor;
mod description;
mod digest;
#[cfg(test)]
mod fixtures;
mod freshness;
mod kept;
mod language;
mod news;
mod page;
mod presentation;
mod search;
mod usage;
mod user_catalog;
mod value_fields;
mod values;
mod version;

pub use comparison::{SearchLimits, ValueText};
pub use freshness::ManifestFreshness;
pub use kept::{KeptCatalogs, MAX_KEPT_CATALOGS};
pub use language::LanguagePreference;
pub use search::SearchSettings;
pub use usage::{Usage, UsageTable, UsageTables};
pub use value_fields::{DeclaredFields, InvalidFields, ValueFieldServices, ValueFields};
pub use values::FieldQuestions;
