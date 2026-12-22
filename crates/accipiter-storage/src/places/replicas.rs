//! A local place serves exactly one replica (OPS-2.9), and the protection of the audit log that
//! the declaration of the seals place gives (OPS-2.13).

use super::declaration::{PlaceDeclaration, PlaceKind, PlaceLocation, StorageDeclaration};
use super::error::StorageError;

/// What `deployment.expected_replicas` declares, as OPS-2.9 reads it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ExpectedReplicas {
    /// Exactly one replica.
    One,
    /// Any other number, or none declared.
    NotOne,
}

/// The durable, seals and work places, the ones that may be local (OPS-2.8).
pub(super) fn shared_places(
    declaration: &StorageDeclaration,
) -> [(PlaceKind, &PlaceDeclaration); 3] {
    [
        (PlaceKind::Durable, &declaration.durable),
        (PlaceKind::Seals, &declaration.seals),
        (PlaceKind::Work, &declaration.work),
    ]
}

/// Checks that no local place of `declaration` would serve more than one replica (OPS-2.9).
/// It reads nothing on the disk.
///
/// # Errors
///
/// [`StorageError::LocalPlaceShared`] naming the first local place, in the order durable,
/// seals, work, copy of the seals, when `replicas` is not [`ExpectedReplicas::One`].
pub fn check_single_replica(
    declaration: &StorageDeclaration,
    replicas: ExpectedReplicas,
) -> Result<(), StorageError> {
    if replicas == ExpectedReplicas::One {
        return Ok(());
    }
    let copy = declaration
        .seals_copy
        .as_ref()
        .map(|place| (PlaceKind::SealsCopy, place));
    let local = shared_places(declaration)
        .into_iter()
        .chain(copy)
        .find(|(_, place)| matches!(place.location, PlaceLocation::Local { .. }));
    match local {
        Some((place, _)) => Err(StorageError::LocalPlaceShared { place }),
        None => Ok(()),
    }
}

/// The protection of the audit log, from the declaration of the seals place and of its copy
/// (OPS-2.13, OPS-2.12).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AuditProtection {
    /// `object_storage`: the seals place is `s3://`.
    ObjectStorage,
    /// `local_with_copy`: the seals place is local and `[storage.seals_copy]` is declared.
    LocalWithCopy,
    /// `local_only`: the seals place is local, with no copy.
    LocalOnly,
}

impl AuditProtection {
    /// The protection that `declaration` gives the audit log.
    #[must_use]
    pub const fn of(declaration: &StorageDeclaration) -> Self {
        match (&declaration.seals.location, &declaration.seals_copy) {
            (PlaceLocation::S3 { .. }, _) => Self::ObjectStorage,
            (PlaceLocation::Local { .. }, Some(_)) => Self::LocalWithCopy,
            (PlaceLocation::Local { .. }, None) => Self::LocalOnly,
        }
    }

    /// The name of the protection, as the status states it (OPS-2.13).
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::ObjectStorage => "object_storage",
            Self::LocalWithCopy => "local_with_copy",
            Self::LocalOnly => "local_only",
        }
    }

    /// What the protection guards against, for the start-up log (OPS-2.13). `local_only` is
    /// never presented as equivalent to `object_storage`.
    #[must_use]
    pub const fn guards_against(self) -> &'static str {
        match self {
            Self::ObjectStorage => {
                "the seals are kept in object storage, apart from the audit log: a change or deletion of the seals is detected even if this computer and its disk are lost"
            }
            Self::LocalWithCopy => {
                "the seals are kept on this computer and copied to another place: a change or deletion of the seals is detected while the copy survives"
            }
            Self::LocalOnly => {
                "the seals are kept only on this computer: a change or deletion of the seals is detected only while the computer and its disk survive"
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use super::*;
    use crate::places::cap::MaxBytes;
    use crate::places::declaration::{BucketName, LocalDeclaration};
    use crate::secrets::SecretReference;

    fn local(path: &str) -> PlaceDeclaration {
        PlaceDeclaration {
            location: PlaceLocation::Local {
                path: PathBuf::from(path),
            },
            max_bytes: MaxBytes::new(1_000).unwrap(),
        }
    }

    fn s3(bucket: &str) -> PlaceDeclaration {
        PlaceDeclaration {
            location: PlaceLocation::S3 {
                bucket: BucketName::new(bucket).unwrap(),
                credentials: SecretReference::named(&format!("storage_{bucket}")).unwrap(),
            },
            max_bytes: MaxBytes::new(1_000).unwrap(),
        }
    }

    fn declaration(seals: PlaceDeclaration) -> StorageDeclaration {
        StorageDeclaration {
            s3: None,
            durable: s3("durable"),
            durable_expiry: None,
            seals,
            work: s3("work"),
            local_temporary: LocalDeclaration {
                path: PathBuf::from("/tmp"),
                max_bytes: MaxBytes::new(1_000).unwrap(),
            },
            seals_copy: None,
        }
    }

    #[test]
    fn ops_2_9_a_local_place_with_more_than_one_replica_does_not_start() {
        let local_seals = declaration(local("/data/seals"));
        let error = check_single_replica(&local_seals, ExpectedReplicas::NotOne).unwrap_err();
        assert_eq!(
            error,
            StorageError::LocalPlaceShared {
                place: PlaceKind::Seals
            }
        );
        assert_eq!(error.code().text(), "ACC_OPS_LOCAL_PLACE_SHARED");
        assert_eq!(
            error.code().message(),
            "A local storage directory is already used by another replica."
        );
        assert_eq!(
            check_single_replica(&local_seals, ExpectedReplicas::One),
            Ok(())
        );
        let only_buckets = declaration(s3("seals"));
        assert_eq!(
            check_single_replica(&only_buckets, ExpectedReplicas::NotOne),
            Ok(())
        );
    }

    #[test]
    fn ops_2_13_the_protection_of_the_audit_log_follows_the_seals_place() {
        let local_only = AuditProtection::of(&declaration(local("/data/seals")));
        assert_eq!(local_only, AuditProtection::LocalOnly);
        assert_eq!(local_only.name(), "local_only");
        assert!(
            local_only
                .guards_against()
                .contains("only while the computer and its disk survive")
        );
        let object_storage = AuditProtection::of(&declaration(s3("seals")));
        assert_eq!(object_storage.name(), "object_storage");
        assert_ne!(object_storage.guards_against(), local_only.guards_against());
        let mut copied = declaration(local("/data/seals"));
        copied.seals_copy = Some(local("/backup/seals"));
        assert_eq!(AuditProtection::of(&copied).name(), "local_with_copy");
    }

    #[test]
    fn ops_2_12_a_local_copy_serves_one_replica() {
        let mut copied = declaration(s3("seals"));
        copied.seals_copy = Some(local("/backup/seals"));
        assert_eq!(
            check_single_replica(&copied, ExpectedReplicas::NotOne),
            Err(StorageError::LocalPlaceShared {
                place: PlaceKind::SealsCopy
            })
        );
        assert_eq!(check_single_replica(&copied, ExpectedReplicas::One), Ok(()));
    }
}
