//! The catalog of a user and the searches over it.
//!
//! [`Usage`] counts how often the queries ask for each metric and field, by which a search orders
//! equal matches (DIS-4.4). [`ValueFields`] says which declared fields may be searched by value
//! (DIS-9.2), and [`search`] and [`ValueText`] compare the text of the two searches. A name nobody asked for counts zero:
//!
//! ```
//! use accipiter_catalog::UsageTable;
//!
//! assert_eq!(UsageTable::default().metric("ENERGY"), 0);
//! ```

#![forbid(unsafe_code)]

mod comparison;
mod usage;
mod value_fields;

pub use comparison::{
    ElementKind, Found, Match, Place, SearchLimits, SearchText, SearchTextRefused, SearchedElement,
    ValueText, search,
};
pub use usage::{Usage, UsageTable};
pub use value_fields::{DeclaredFields, InvalidFields, ValueFieldServices, ValueFields};
