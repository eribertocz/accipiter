//! The configuration: its schema, the validation of its files and the report of
//! `accipiter check` (ADM-2).

mod key_path;
mod problem;
mod report;
mod schema;
mod validation;

pub use report::check;
pub use schema::reference as reference_schema;
