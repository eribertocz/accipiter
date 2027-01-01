//! The configuration: its schema, the validation of its files and the report of
//! `accipiter check` (ADM-2).

mod api_answers;
mod audit_forward;
mod cache;
mod clients;
mod defaults;
mod discover;
mod door;
mod executor;
mod form;
mod jobs;
mod key_path;
mod limits;
mod listen;
mod mcp_door;
mod merged;
mod mergus;
#[cfg(test)]
mod one_computer_tests;
mod positions;
mod problem;
mod report;
mod revocations;
mod schema;
mod seal_services;
mod secret_files;
mod sessions;
mod settings;
mod startup;
mod validation;

pub use audit_forward::AuditForwardSettings;
pub use cache::CacheConfiguration;
pub use door::{DeclaredDoor, DoorDeclaration, TlsDeclaration};
pub use jobs::JobsConfiguration;
#[cfg(test)]
pub use limits::GENERAL_LIMITS;
pub use mergus::CatalogDeclaration;
#[cfg(test)]
pub use mergus::{MERGUS_CATALOG, MergusSettings};
pub use report::{check, load, load_within_memory, load_without_secrets};
pub use schema::reference as reference_schema;
pub use seal_services::TimestampServiceSettings;
pub use secret_files::{problems as secret_file_problems, secret_reference};
#[cfg(test)]
pub use sessions::SESSION_KEYS;
pub use sessions::SessionConfiguration;
pub use settings::{Configuration, KeptConfiguration};
pub use startup::StartupSettings;
#[cfg(test)]
pub use startup::{BUSINESS_TIME_ZONE, STARTUP_KEYS};
