//! Accipiter's own S3 client (TEC-4.3): only what the places need (OPS-2).
//!
//! Put, conditional put (`If-None-Match: *` and `If-Match`), get, whole or part by part,
//! head, list (`ListObjectsV2`) and delete, signed with Signature Version 4 on `aws-lc-rs`
//! ([`authorization`]).
//! Nothing it returns carries a credential or a message of the store (ENG-3.10).

mod address;
mod body;
mod client;
mod date;
mod encoding;
mod list;
mod open;
mod payload;
mod signing;

pub use client::{BucketAddress, FetchedObject, PutCondition, PutOutcome, S3Bucket, S3Error};
pub use date::AmzDate;
pub use list::ListedObject;
pub use open::OpenedObject;
pub use signing::{
    EMPTY_PAYLOAD_SHA256, SignedRequest, SigningCredentials, authorization, canonical_request,
    payload_sha256,
};
