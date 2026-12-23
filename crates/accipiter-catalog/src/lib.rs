//! The catalog of a user: what `describe` of Menura returns for one model and one security
//! context, presented as `accipiter.catalog` (DIS-2), one element of it and what can be combined
//! (DIS-3), and what changed between two models (DIS-8.2).
//!
//! Every function here is pure over the description: no I/O and no clock. Nothing outside the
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
mod cursor;
mod description;
mod digest;
mod kept;
mod language;
mod news;
mod page;
mod presentation;
mod user_catalog;
mod version;

pub use kept::{KeptCatalogs, MAX_KEPT_CATALOGS};
pub use language::LanguagePreference;
