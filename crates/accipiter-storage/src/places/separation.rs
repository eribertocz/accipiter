//! The seals place shares no bucket and no credentials with any other place (OPS-2.1, AUD-7.3),
//! and neither does the copy of the seals (OPS-2.12).

use std::path::PathBuf;

use crate::secrets::{S3Credentials, SecretReference};

use super::declaration::{BucketName, PlaceKind};
use super::error::{Shared, StorageError};

/// A place resolved for the check: its bucket and credentials, or its canonical directory.
pub(super) enum Resolved<'place> {
    S3 {
        bucket: &'place BucketName,
        secret: &'place SecretReference,
        credentials: &'place S3Credentials,
    },
    Local {
        directory: &'place PathBuf,
    },
}

/// Checks the seals place against every other place, in the order given.
///
/// # Errors
///
/// [`StorageError::SealsNotSeparate`] naming the first other place that shares a bucket (or a
/// directory, or one inside the other) and, failing that, credentials: the same secret or the
/// same access key.
pub(super) fn check(
    seals: &Resolved<'_>,
    others: &[(PlaceKind, Resolved<'_>)],
) -> Result<(), StorageError> {
    for (other, resolved) in others {
        if let Some(shared) = shared(seals, resolved) {
            return Err(StorageError::SealsNotSeparate {
                other: *other,
                shared,
            });
        }
    }
    Ok(())
}

/// Checks the copy of the seals against every place, in the order given (OPS-2.12).
///
/// # Errors
///
/// [`StorageError::SealsCopyNotSeparate`] naming the first place that shares a bucket, a
/// directory (the same, or one inside the other) or credentials with the copy.
pub(super) fn check_copy(
    copy: &Resolved<'_>,
    others: &[(PlaceKind, Resolved<'_>)],
) -> Result<(), StorageError> {
    for (other, resolved) in others {
        if let Some(shared) = shared(copy, resolved) {
            return Err(StorageError::SealsCopyNotSeparate {
                other: *other,
                shared,
            });
        }
    }
    Ok(())
}

fn shared(seals: &Resolved<'_>, other: &Resolved<'_>) -> Option<Shared> {
    match (seals, other) {
        (
            Resolved::S3 {
                bucket,
                secret,
                credentials,
            },
            Resolved::S3 {
                bucket: other_bucket,
                secret: other_secret,
                credentials: other_credentials,
            },
        ) => {
            if bucket == other_bucket {
                Some(Shared::Bucket)
            } else if secret == other_secret
                || credentials.access_key_id() == other_credentials.access_key_id()
            {
                Some(Shared::Credentials)
            } else {
                None
            }
        }
        (
            Resolved::Local { directory },
            Resolved::Local {
                directory: other_directory,
            },
        ) => (directory.starts_with(other_directory) || other_directory.starts_with(directory))
            .then_some(Shared::Directory),
        _ => None,
    }
}
