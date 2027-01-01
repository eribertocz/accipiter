//! Storage places (OPS-2), Accipiter's own S3 client (TEC-4.3), the secrets directory
//! (OPS-4.1), the check that a directory is private (TEC-1.7, EXD-3.5) and the read-only Mergus
//! catalog (SES-6.6), the receipts kept in the durable place (API-4.2), and the statuses of the
//! requests with their cancellation marks (API-6), each with the digest of its owner (OPS-2.14),
//! the jobs and their sealed results (JOB-1.4a) and the idempotency keys (REC-10.3b),
//! the durable place as a dependency of `/readyz` (API-9.2), and the encrypted spools of the
//! streamed deliveries on the local disk (LIM-7.2a).
//!
//! The owner of a kept receipt or of a request status is kept only as its owner digest, which an
//! owner matches in either form (OPS-2.14, OPS-2.14b):
//!
//! ```
//! use accipiter_ports::{IssuerId, Subject};
//! use accipiter_storage::OwnerDigestKey;
//!
//! let key = OwnerDigestKey::new(&[7; 32]);
//! let issuer = IssuerId::new("company".to_owned()).unwrap();
//! let subject = Subject::new("analyst-1".to_owned()).unwrap();
//! let stored = key.digest(&issuer, &subject);
//! assert!(stored.starts_with("k1:"));
//! assert!(key.matches(&stored, &issuer, &subject));
//! let other = Subject::new("analyst-2".to_owned()).unwrap();
//! assert!(!key.matches(&stored, &issuer, &other));
//! ```

#![forbid(unsafe_code)]

pub mod idempotency;
pub mod jobs;
pub mod mergus;
mod owner_digest;
pub mod places;
mod private_directory;
mod readiness;
pub mod receipts;
pub mod requests;
pub mod s3;
pub mod secrets;
pub mod spool;
#[cfg(test)]
mod test_store;

pub use owner_digest::OwnerDigestKey;
pub use private_directory::PlatformDirectoryCheck;
pub use readiness::StoreReadiness;
