//! Storage places (OPS-2), Accipiter's own S3 client (TEC-4.3), the secrets directory
//! (OPS-4.1), the check that a directory is private (TEC-1.7, EXD-3.5) and the read-only Mergus
//! catalog (SES-6.6).

#![forbid(unsafe_code)]

pub mod mergus;
pub mod places;
mod private_directory;
pub mod s3;
pub mod secrets;

pub use private_directory::PlatformDirectoryCheck;
