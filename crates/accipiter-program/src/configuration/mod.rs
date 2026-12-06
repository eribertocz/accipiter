//! The configuration: its schema, the validation of its files and the report of
//! `accipiter check` (ADM-2).

mod executor;
mod form;
mod key_path;
mod limits;
mod merged;
mod mergus;
mod problem;
mod report;
mod schema;
mod settings;
mod startup;
mod validation;

#[cfg(test)]
pub use limits::GENERAL_LIMITS;
#[cfg(test)]
pub use mergus::MERGUS_CATALOG;
pub use mergus::MergusSettings;
pub use report::{check, load};
pub use schema::reference as reference_schema;
pub use settings::Configuration;
pub use startup::StartupSettings;
#[cfg(test)]
pub use startup::{BUSINESS_TIME_ZONE, STARTUP_KEYS};
