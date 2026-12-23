//! The catalog of a user and the searches over it.
//!
//! [`Usage`] counts how often the queries ask for each metric and field, by which a search orders
//! equal matches (DIS-4.4). A name nobody asked for counts zero:
//!
//! ```
//! use accipiter_catalog::UsageTable;
//!
//! assert_eq!(UsageTable::default().metric("ENERGY"), 0);
//! ```

#![forbid(unsafe_code)]

mod usage;

pub use usage::{Usage, UsageTable};
