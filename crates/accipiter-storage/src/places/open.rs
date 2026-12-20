//! Opening the declared places (OPS-2.1): credentials, the seals check and the stores.

use std::path::PathBuf;
use std::sync::Arc;

use accipiter_ports::Clock;

use crate::s3::{BucketAddress, S3Bucket};
use crate::secrets::{S3Credentials, SecretsDirectory};

use super::declaration::{
    BucketName, DeclarationFault, PlaceDeclaration, PlaceKind, PlaceLocation, S3Endpoint,
    StorageDeclaration,
};
use super::error::StorageError;
use super::expiry::ExpiryPlace;
use super::local::{LocalDirectory, LockFailure};
use super::place::{Place, Store};
use super::separation::{self, Resolved};
use super::work::WorkPlace;

/// The four open places (OPS-2), and the durable place as the expiry opens it.
#[derive(Debug)]
pub struct Places {
    durable: Place,
    durable_expiry: Option<ExpiryPlace>,
    seals: Place,
    work: WorkPlace,
    local_temporary: Place,
}

/// Where a declared place is, with what reaching it needs.
enum Target<'declaration> {
    S3 {
        bucket: &'declaration BucketName,
        secret: &'declaration crate::secrets::SecretName,
        credentials: S3Credentials,
    },
    Local {
        directory: PathBuf,
    },
}

impl Places {
    /// Opens every place of `declaration`, reading the credentials of each `s3://` place from
    /// `secrets` (OPS-4.1a). Requests to a bucket are signed at the time of `clock` (ENG-4.2).
    /// Nothing is written.
    ///
    /// # Errors
    ///
    /// In this order: [`StorageError::Declaration`] when an `s3://` place has no
    /// `[storage.s3]`; [`StorageError::Secret`] when credentials cannot be read;
    /// [`StorageError::Unavailable`] when a local directory does not exist;
    /// [`StorageError::PlacesNested`] when the durable and work directories are one inside the
    /// other (OPS-2.8); [`StorageError::SealsNotSeparate`] when the seals place shares a bucket,
    /// a directory or credentials with another place (OPS-2.1); then, place by place,
    /// [`StorageError::LocalPlaceShared`] when another process holds the lock of a local
    /// durable, seals or work place (OPS-2.9), [`StorageError::Unavailable`] when its directory
    /// cannot be written or a place cannot be listed.
    ///
    /// The lock of each local durable, seals and work place is held until the [`Places`] are
    /// dropped (OPS-2.9).
    pub async fn open(
        declaration: &StorageDeclaration,
        secrets: &SecretsDirectory,
        clock: Arc<dyn Clock>,
    ) -> Result<Self, StorageError> {
        let places = declaration.places();
        let mut targets = Vec::with_capacity(places.len());
        for (kind, place) in &places {
            targets.push(target(*kind, place, declaration.s3.as_ref(), secrets)?);
        }
        check_nested(&places, &targets)?;
        check_seals(&places, &targets)?;
        let mut opened = Vec::with_capacity(places.len());
        for ((kind, place), target) in places.iter().zip(targets) {
            let store = store(*kind, target, declaration.s3.as_ref(), &clock, Lock::Take)?;
            opened.push(Place::open(*kind, store, place.max_bytes).await?);
        }
        let [durable, seals, work, local_temporary] =
            <[Place; 4]>::try_from(opened).map_err(|_| StorageError::Unavailable {
                place: PlaceKind::Durable,
            })?;
        let durable_expiry = open_expiry(declaration, secrets, &clock).await?;
        Ok(Self {
            durable,
            durable_expiry,
            seals,
            work: WorkPlace::new(work),
            local_temporary,
        })
    }

    /// The durable place.
    #[must_use]
    pub const fn durable(&self) -> &Place {
        &self.durable
    }

    /// The durable place as the expiry of the audit log opens it, the only one that deletes
    /// there (OPS-2.2, AUD-9.9): `None` on object storage without `[storage.durable_expiry]`.
    #[must_use]
    pub const fn durable_expiry(&self) -> Option<&ExpiryPlace> {
        self.durable_expiry.as_ref()
    }

    /// Whether the durable place is on object storage.
    #[must_use]
    pub const fn durable_is_object_storage(&self) -> bool {
        self.durable.is_object_storage()
    }

    /// The seals place.
    #[must_use]
    pub const fn seals(&self) -> &Place {
        &self.seals
    }

    /// The work place, the only one that deletes (OPS-2.2, OPS-2.5).
    #[must_use]
    pub const fn work(&self) -> &WorkPlace {
        &self.work
    }

    /// The local temporary disk.
    #[must_use]
    pub const fn local_temporary(&self) -> &Place {
        &self.local_temporary
    }

    /// The place `kind`. The work place is returned without its deletion.
    #[must_use]
    pub const fn place(&self, kind: PlaceKind) -> &Place {
        match kind {
            PlaceKind::Durable => &self.durable,
            PlaceKind::Seals => &self.seals,
            PlaceKind::Work => self.work.place(),
            PlaceKind::LocalTemporary => &self.local_temporary,
        }
    }
}

/// Opens only the place `kind` of `declaration`, as [`Places::open`] opens it, without the
/// seals check: the read-only check of one place by `accipiter check --connect` (ADM-2.4a).
/// Nothing is written: its credentials are read and its objects listed.
///
/// # Errors
///
/// [`StorageError::Declaration`] when an `s3://` place has no `[storage.s3]`;
/// [`StorageError::Secret`] when its credentials cannot be read; [`StorageError::Unavailable`]
/// when it cannot be reached or listed.
pub async fn open_place(
    kind: PlaceKind,
    declaration: &StorageDeclaration,
    secrets: &SecretsDirectory,
    clock: Arc<dyn Clock>,
) -> Result<Place, StorageError> {
    let places = declaration.places();
    let (_, place) = places
        .iter()
        .find(|(declared, _)| *declared == kind)
        .ok_or(StorageError::Unavailable { place: kind })?;
    let target = target(kind, place, declaration.s3.as_ref(), secrets)?;
    let store = store(kind, target, declaration.s3.as_ref(), &clock, Lock::Leave)?;
    Place::open(kind, store, place.max_bytes).await
}

/// The durable place opened for the expiry: the durable bucket with the credential of
/// `[storage.durable_expiry]`, the durable directory itself (whose lock the durable place already
/// holds), or `None` on object storage without
/// that credential (OPS-2.2, AUD-9.9).
async fn open_expiry(
    declaration: &StorageDeclaration,
    secrets: &SecretsDirectory,
    clock: &Arc<dyn Clock>,
) -> Result<Option<ExpiryPlace>, StorageError> {
    let durable = &declaration.durable;
    let location = match (&durable.location, &declaration.durable_expiry) {
        (PlaceLocation::S3 { bucket, .. }, Some(credentials)) => PlaceLocation::S3 {
            bucket: bucket.clone(),
            credentials: credentials.clone(),
        },
        (PlaceLocation::S3 { .. }, None) => return Ok(None),
        (PlaceLocation::Local { path }, _) => PlaceLocation::Local { path: path.clone() },
    };
    let place = PlaceDeclaration {
        location,
        max_bytes: durable.max_bytes,
    };
    let kind = PlaceKind::Durable;
    let target = target(kind, &place, declaration.s3.as_ref(), secrets)?;
    let store = store(kind, target, declaration.s3.as_ref(), clock, Lock::Leave)?;
    Ok(Some(ExpiryPlace::new(
        Place::open(kind, store, place.max_bytes).await?,
    )))
}

/// Reads what reaching the place `kind` needs: its credentials, or its canonical directory.
fn target<'declaration>(
    kind: PlaceKind,
    place: &'declaration PlaceDeclaration,
    endpoint: Option<&S3Endpoint>,
    secrets: &SecretsDirectory,
) -> Result<Target<'declaration>, StorageError> {
    match &place.location {
        PlaceLocation::S3 {
            bucket,
            credentials,
        } => {
            if endpoint.is_none() {
                return Err(StorageError::Declaration(
                    DeclarationFault::S3EndpointMissing,
                ));
            }
            Ok(Target::S3 {
                bucket,
                secret: credentials,
                credentials: secrets.s3_credentials(credentials)?,
            })
        }
        PlaceLocation::Local { path } => Ok(Target::Local {
            directory: std::fs::canonicalize(path)
                .map_err(|_| StorageError::Unavailable { place: kind })?,
        }),
    }
}

fn resolved<'target>(target: &'target Target<'_>) -> Resolved<'target> {
    match target {
        Target::S3 {
            bucket,
            secret,
            credentials,
        } => Resolved::S3 {
            bucket,
            secret,
            credentials,
        },
        Target::Local { directory } => Resolved::Local { directory },
    }
}

/// Checks the seals place against the others (OPS-2.1).
fn check_seals(
    places: &[(PlaceKind, PlaceDeclaration)],
    targets: &[Target<'_>],
) -> Result<(), StorageError> {
    let (seals, others): (Vec<_>, Vec<_>) = places
        .iter()
        .zip(targets)
        .map(|((kind, _), target)| (*kind, resolved(target)))
        .partition(|(kind, _)| *kind == PlaceKind::Seals);
    match seals.first() {
        Some((_, seals)) => separation::check(seals, &others),
        None => Ok(()),
    }
}

/// Checks that the directories of the durable and work places are not one inside the other
/// (OPS-2.8, #372). The seals place is checked next, with its own code.
fn check_nested(
    places: &[(PlaceKind, PlaceDeclaration)],
    targets: &[Target<'_>],
) -> Result<(), StorageError> {
    let directories: Vec<(PlaceKind, &PathBuf)> = places
        .iter()
        .zip(targets)
        .filter(|((kind, _), _)| matches!(kind, PlaceKind::Durable | PlaceKind::Work))
        .filter_map(|((kind, _), target)| match target {
            Target::Local { directory } => Some((*kind, directory)),
            Target::S3 { .. } => None,
        })
        .collect();
    for (index, (first, directory)) in directories.iter().enumerate() {
        for (second, other) in directories.iter().skip(index + 1) {
            if directory.starts_with(other) || other.starts_with(directory) {
                return Err(StorageError::PlacesNested {
                    first: *first,
                    second: *second,
                });
            }
        }
    }
    Ok(())
}

/// Whether opening a local place takes its lock (OPS-2.9).
#[derive(Clone, Copy)]
enum Lock {
    /// Take and hold the lock: `serve`.
    Take,
    /// Leave the lock alone: the read-only check of one place (ADM-2.4a).
    Leave,
}

/// The store of the place `kind`: a bucket through `endpoint`, or a directory, locked when
/// `lock` says so and the place is the durable, seals or work place.
fn store(
    kind: PlaceKind,
    target: Target<'_>,
    endpoint: Option<&S3Endpoint>,
    clock: &Arc<dyn Clock>,
    lock: Lock,
) -> Result<Store, StorageError> {
    let unavailable = StorageError::Unavailable { place: kind };
    match (target, endpoint) {
        (
            Target::S3 {
                bucket,
                credentials,
                ..
            },
            Some(endpoint),
        ) => {
            let address = BucketAddress {
                endpoint: endpoint.endpoint(),
                region: endpoint.region(),
                path_style: endpoint.path_style(),
                bucket: bucket.as_str(),
                allow_http: endpoint.is_http(),
            };
            S3Bucket::new(&address, credentials, Arc::clone(clock))
                .map(|bucket| Store::S3(Box::new(bucket)))
                .map_err(|_| unavailable)
        }
        (Target::S3 { .. }, None) => Err(StorageError::Declaration(
            DeclarationFault::S3EndpointMissing,
        )),
        (Target::Local { directory }, _) => match (lock, kind) {
            (Lock::Leave, _) | (_, PlaceKind::LocalTemporary) => LocalDirectory::open(&directory)
                .map(Store::Local)
                .map_err(|_| unavailable),
            (Lock::Take, PlaceKind::Durable | PlaceKind::Seals | PlaceKind::Work) => {
                LocalDirectory::open_locked(&directory)
                    .map(Store::Local)
                    .map_err(|failure| match failure {
                        LockFailure::Held => StorageError::LocalPlaceShared { place: kind },
                        LockFailure::Unavailable => unavailable,
                    })
            }
        },
    }
}
