//! The catalog of a user: what `describe` of Menura returns for one model and one security
//! context, presented as `accipiter.catalog` (DIS-2), one element of it and what can be combined
//! (DIS-3), and what changed between two models (DIS-8.2); and what the two searches over it
//! need: the comparison of texts ([`search`], [`ValueText`]), the count of the use that orders
//! equal matches ([`Usage`], DIS-4.4) and the fields searchable by value ([`ValueFields`],
//! DIS-9.2).
//!
//! What is made of a description is pure: no I/O and no clock. Nothing outside the
//! description is known here, so no answer can tell that something else exists (DIS-1.2), and an
//! unauthorized reference is the same as one that does not exist (DIS-1.3a).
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
mod kept;
mod language;
mod news;
mod page;
mod presentation;
mod usage;
mod user_catalog;
mod value_fields;
mod version;

pub use comparison::{
    Found, Match, Place, SearchLimits, SearchText, SearchTextRefused, SearchedCatalog, ValueText,
    search,
};
pub use kept::{KeptCatalogs, MAX_KEPT_CATALOGS};
pub use language::LanguagePreference;
pub use usage::{Usage, UsageTable};
pub use value_fields::{DeclaredFields, InvalidFields, ValueFieldServices, ValueFields};
