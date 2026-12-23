//! What the discover functions compute (DIS): the question "values of a field" asks the compiler
//! (DIS-5, [`FieldQuestions`]) and the freshness of the datasets of a user (DIS-6,
//! [`ManifestFreshness`]).
//!
//! Everything here is a pure function of what the core hands over: the description the compiler
//! gives of the model for one identity (DIS-1.1), the manifest of the adopted publication and an
//! instant. This crate calls no other component, reads no data and keeps no catalog of its own.
//!
//! ```
//! use accipiter_catalog::FieldQuestions;
//! use accipiter_ports::{ValuesAsked, ValuesQuestions, ValuesRefusal};
//!
//! let asked = ValuesAsked {
//!     field: "ZONES.NAME".to_owned(),
//!     contains: None,
//!     filter: None,
//!     limit: 10,
//! };
//! let refused = FieldQuestions.question(br#"{"datasets": []}"#, &asked);
//! assert_eq!(refused, Err(ValuesRefusal::NotFound));
//! ```

#![forbid(unsafe_code)]

mod description;
mod freshness;
mod values;

pub use freshness::ManifestFreshness;
pub use values::FieldQuestions;
