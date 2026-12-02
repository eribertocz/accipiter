//! Opening the declared places (OPS-2.1): credentials, the seals check and the stores.

use std::path::PathBuf;
use std::sync::Arc;

use object_store::ObjectStore;
use object_store::aws::{AmazonS3Builder, S3ConditionalPut};
use object_store::local::LocalFileSystem;

use crate::secrets::{S3Credentials, SecretsDirectory};

use super::declaration::{
    BucketName, DeclarationFault, PlaceDeclaration, PlaceKind, PlaceLocation, S3Endpoint,
    StorageDeclaration,
};
use super::error::StorageError;
use super::place::Place;
use super::separation::{self, Resolved};

/// The four open places (OPS-2).
#[derive(Debug)]
pub struct Places {
    durable: Place,
    seals: Place,
    work: Place,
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
    /// `secrets` (OPS-4.1a). Nothing is written.
    ///
    /// # Errors
    ///
    /// In this order: [`StorageError::Declaration`] when an `s3://` place has no
    /// `[storage.s3]`; [`StorageError::Secret`] when credentials cannot be read;
    /// [`StorageError::Unavailable`] when a local directory does not exist;
    /// [`StorageError::SealsNotSeparate`] when the seals place shares a bucket, a directory or
    /// credentials with another place (OPS-2.1); [`StorageError::Unavailable`] when a place
    /// cannot be listed.
    pub async fn open(
        declaration: &StorageDeclaration,
        secrets: &SecretsDirectory,
    ) -> Result<Self, StorageError> {
        let places = declaration.places();
        let mut targets = Vec::with_capacity(places.len());
        for (kind, place) in &places {
            targets.push(target(*kind, place, declaration.s3.as_ref(), secrets)?);
        }
        let resolved: Vec<(PlaceKind, Resolved<'_>)> = places
            .iter()
            .zip(&targets)
            .map(|((kind, _), target)| (*kind, resolved(target)))
            .collect();
        let (seals, others): (Vec<_>, Vec<_>) = resolved
            .into_iter()
            .partition(|(kind, _)| *kind == PlaceKind::Seals);
        if let Some((_, seals)) = seals.first() {
            separation::check(seals, &others)?;
        }
        let mut opened = Vec::with_capacity(places.len());
        for ((kind, place), target) in places.iter().zip(targets) {
            let store = store(*kind, target, declaration.s3.as_ref())?;
            opened.push(Place::over_store(*kind, store, place.max_bytes).await?);
        }
        let [durable, seals, work, local_temporary] =
            <[Place; 4]>::try_from(opened).map_err(|_| StorageError::Unavailable {
                place: PlaceKind::Durable,
            })?;
        Ok(Self {
            durable,
            seals,
            work,
            local_temporary,
        })
    }

    /// The durable place.
    #[must_use]
    pub const fn durable(&self) -> &Place {
        &self.durable
    }

    /// The seals place.
    #[must_use]
    pub const fn seals(&self) -> &Place {
        &self.seals
    }

    /// The work place.
    #[must_use]
    pub const fn work(&self) -> &Place {
        &self.work
    }

    /// The local temporary disk.
    #[must_use]
    pub const fn local_temporary(&self) -> &Place {
        &self.local_temporary
    }

    /// The place `kind`.
    #[must_use]
    pub const fn place(&self, kind: PlaceKind) -> &Place {
        match kind {
            PlaceKind::Durable => &self.durable,
            PlaceKind::Seals => &self.seals,
            PlaceKind::Work => &self.work,
            PlaceKind::LocalTemporary => &self.local_temporary,
        }
    }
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

/// The store of the place `kind`: a bucket through `endpoint`, or a directory.
fn store(
    kind: PlaceKind,
    target: Target<'_>,
    endpoint: Option<&S3Endpoint>,
) -> Result<Arc<dyn ObjectStore>, StorageError> {
    let unavailable = |_| StorageError::Unavailable { place: kind };
    match (target, endpoint) {
        (
            Target::S3 {
                bucket,
                credentials,
                ..
            },
            Some(endpoint),
        ) => {
            let store = AmazonS3Builder::new()
                .with_bucket_name(bucket.as_str())
                .with_region(endpoint.region())
                .with_endpoint(endpoint.endpoint())
                .with_allow_http(endpoint.is_http())
                .with_virtual_hosted_style_request(!endpoint.path_style())
                .with_access_key_id(credentials.access_key_id())
                .with_secret_access_key(credentials.secret_access_key())
                .with_conditional_put(S3ConditionalPut::ETagMatch)
                .build()
                .map_err(unavailable)?;
            Ok(Arc::new(store))
        }
        (Target::S3 { .. }, None) => Err(StorageError::Declaration(
            DeclarationFault::S3EndpointMissing,
        )),
        (Target::Local { directory }, _) => Ok(Arc::new(
            LocalFileSystem::new_with_prefix(directory).map_err(unavailable)?,
        )),
    }
}
