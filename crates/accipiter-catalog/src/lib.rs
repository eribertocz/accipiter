//! What the discover functions make of the model description and the manifest (DIS): the catalog
//! of a user, presented as `accipiter.catalog` (DIS-2), one element of it and what can be combined
//! (DIS-3), what changed between two models (DIS-8.2), the question "values of a field" asks the
//! compiler (DIS-5, [`FieldQuestions`]) and the freshness of the datasets of a user (DIS-6,
//! [`ManifestFreshness`]).
//!
//! Every function here is pure over what the core hands it: no I/O and no clock. Nothing outside
//! the description is known here, so no answer can tell that something else exists (DIS-1.2), and
//! an unauthorized reference is the same as one that does not exist (DIS-1.3a).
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
mod user_catalog;
mod values;
mod version;

pub use freshness::ManifestFreshness;
pub use kept::{KeptCatalogs, MAX_KEPT_CATALOGS};
pub use language::LanguagePreference;
pub use values::FieldQuestions;
