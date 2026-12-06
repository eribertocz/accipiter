//! Storage places (OPS-2), Accipiter's own S3 client (TEC-4.3), the secrets directory
//! (OPS-4.1), the check that a directory is private (TEC-1.7, EXD-3.5) and the read-only Mergus
//! catalog (SES-6.6), the receipts kept in the durable place (API-4.2), and the statuses of the
//! requests with their cancellation marks (API-6).

#![forbid(unsafe_code)]

pub mod mergus;
mod owner_digest;
pub mod places;
mod private_directory;
pub mod receipts;
pub mod requests;
pub mod s3;
pub mod secrets;

pub use private_directory::PlatformDirectoryCheck;
