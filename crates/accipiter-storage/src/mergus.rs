//! The Mergus catalog: the place where Mergus publishes, which Accipiter only reads (SES-6.6).
//!
//! A bucket is reached through `[storage.s3]`, like Accipiter's own places (OPS-2.1), with the
//! credentials of `mergus.credentials`; a local directory is read as it is (ADM-10.13). It is not one of Accipiter's places: it has no size cap
//! and is never written (OPS-2.6 and OPS-2.7 do not apply to it).

use std::fmt;
use std::future::{Future, ready};
use std::path::PathBuf;
use std::sync::Arc;

use accipiter_ports::{Clock, ObjectKey, ReadOnlyStore, StoreError};

use crate::places::{BucketName, S3Endpoint, list_of_directory, read_from_directory};
use crate::s3::{BucketAddress, S3Bucket};
use crate::secrets::S3Credentials;

/// Where the Mergus catalog root is: `mergus.catalog_url`, `s3://<bucket>` or
/// `s3://<bucket>/<prefix>` with an optional final `/`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CatalogLocation {
    bucket: BucketName,
    prefix: Option<ObjectKey>,
}

impl CatalogLocation {
    /// The location of the URL `url`, or `None` when it is not `s3://<bucket>[/<prefix>][/]`
    /// with a prefix that is an object key.
    #[must_use]
    pub fn from_url(url: &str) -> Option<Self> {
        let rest = url.strip_prefix("s3://")?;
        let (bucket, prefix) = match rest.split_once('/') {
            Some((bucket, prefix)) => (bucket, prefix.strip_suffix('/').unwrap_or(prefix)),
            None => (rest, ""),
        };
        let prefix = if prefix.is_empty() {
            None
        } else {
            Some(ObjectKey::new(prefix)?)
        };
        Some(Self {
            bucket: BucketName::new(bucket)?,
            prefix,
        })
    }

    /// The bucket.
    #[must_use]
    pub const fn bucket(&self) -> &BucketName {
        &self.bucket
    }

    /// The key in the bucket of the catalog key `key`.
    fn object(&self, key: &ObjectKey) -> String {
        match &self.prefix {
            Some(prefix) => format!("{prefix}/{key}"),
            None => key.as_str().to_owned(),
        }
    }

    /// The catalog key of the key `object` of the bucket: the inverse of [`Self::object`].
    fn key(&self, object: &str) -> Option<ObjectKey> {
        let relative = match &self.prefix {
            Some(prefix) => object.strip_prefix(prefix.as_str())?.strip_prefix('/')?,
            None => object,
        };
        ObjectKey::new(relative)
    }
}

/// The Mergus catalog, read through S3 with read-only credentials.
pub struct MergusCatalog {
    location: CatalogLocation,
    bucket: S3Bucket,
}

impl fmt::Debug for MergusCatalog {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("MergusCatalog")
            .field("location", &self.location)
            .finish_non_exhaustive()
    }
}

impl MergusCatalog {
    /// The catalog at `location`, reached through `endpoint` with `credentials`; requests are
    /// signed at the time of `clock` (ENG-4.2).
    ///
    /// # Errors
    ///
    /// [`StoreError::Unavailable`] when the client cannot be built: the certificate
    /// authorities of the platform cannot be read.
    pub fn new(
        location: CatalogLocation,
        endpoint: &S3Endpoint,
        credentials: S3Credentials,
        clock: Arc<dyn Clock>,
    ) -> Result<Self, StoreError> {
        let address = BucketAddress {
            endpoint: endpoint.endpoint(),
            region: endpoint.region(),
            path_style: endpoint.path_style(),
            bucket: location.bucket.as_str(),
            allow_http: endpoint.is_http(),
        };
        let bucket =
            S3Bucket::new(&address, credentials, clock).map_err(|_| StoreError::Unavailable)?;
        Ok(Self { location, bucket })
    }
}

impl ReadOnlyStore for MergusCatalog {
    async fn read(&self, key: &ObjectKey) -> Result<Option<Vec<u8>>, StoreError> {
        self.bucket
            .get(&self.location.object(key))
            .await
            .map(|object| object.map(|object| object.bytes))
            .map_err(|_| StoreError::Unavailable)
    }

    async fn list(&self, prefix: &ObjectKey) -> Result<Vec<ObjectKey>, StoreError> {
        let listed = self
            .bucket
            .list(&format!("{}/", self.location.object(prefix)))
            .await
            .map_err(|_| StoreError::Unavailable)?;
        let names = listed.iter().map(|object| object.key.as_str());
        let mut keys: Vec<ObjectKey> = names.filter_map(|key| self.location.key(key)).collect();
        keys.sort_unstable();
        Ok(keys)
    }
}

/// The Mergus catalog in a local directory, its root (ADM-10.13): the object of a key is the file
/// at that path under it.
#[derive(Debug)]
pub struct MergusDirectory(PathBuf);

impl MergusDirectory {
    /// The catalog whose root is `root`, which is looked for at each read.
    #[must_use]
    pub const fn new(root: PathBuf) -> Self {
        Self(root)
    }
}

impl ReadOnlyStore for MergusDirectory {
    /// The content of the file of `key`, or `None` when there is none. A directory that is
    /// missing or cannot be read is a catalog that does not answer.
    fn read(
        &self,
        key: &ObjectKey,
    ) -> impl Future<Output = Result<Option<Vec<u8>>, StoreError>> + Send {
        ready(read_from_directory(&self.0, key).map_err(|_| StoreError::Unavailable))
    }

    /// The keys of the files under the directory of `prefix`. As in [`Self::read`], a root that is
    /// missing is a catalog that does not answer.
    fn list(
        &self,
        prefix: &ObjectKey,
    ) -> impl Future<Output = Result<Vec<ObjectKey>, StoreError>> + Send {
        ready(list_of_directory(&self.0, prefix).map_err(|_| StoreError::Unavailable))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn key(text: &str) -> ObjectKey {
        ObjectKey::new(text).unwrap()
    }

    #[test]
    fn ses_6_2_the_catalog_url_names_a_bucket_and_an_optional_prefix() {
        let root = CatalogLocation::from_url("s3://mergus-catalog").unwrap();
        assert_eq!(root.bucket().as_str(), "mergus-catalog");
        assert_eq!(root.object(&key("envs/prod/latest")), "envs/prod/latest");
        for url in ["s3://lake/gold/catalog", "s3://lake/gold/catalog/"] {
            let nested = CatalogLocation::from_url(url).unwrap();
            assert_eq!(nested.bucket().as_str(), "lake");
            let object = "gold/catalog/envs/prod/latest";
            assert_eq!(nested.object(&key("envs/prod/latest")), object);
            assert_eq!(nested.key(object), Some(key("envs/prod/latest")));
            assert_eq!(nested.key("gold/catalogue/envs"), None);
        }
        assert_eq!(
            CatalogLocation::from_url("s3://lake/").unwrap(),
            CatalogLocation::from_url("s3://lake").unwrap()
        );
        for url in [
            "",
            "s3://",
            "https://lake/catalog",
            "s3:///catalog",
            "s3://lake/../other",
            "s3://lake//catalog",
            "s3://la ke",
        ] {
            assert_eq!(CatalogLocation::from_url(url), None, "{url:?}");
        }
    }

    #[test]
    fn adm_10_13_a_local_catalog_is_read_and_a_missing_one_does_not_answer() {
        let root = std::env::temp_dir().join(format!("accipiter-mergus-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let catalog = MergusDirectory::new(root.clone());
        let runtime = tokio::runtime::Builder::new_current_thread()
            .build()
            .unwrap();
        let read = |name: &str| runtime.block_on(catalog.read(&key(name)));
        assert_eq!(read("envs/prod/latest"), Err(StoreError::Unavailable));
        std::fs::create_dir_all(root.join("envs/prod")).unwrap();
        assert_eq!(read("envs/prod/latest"), Ok(None));
        std::fs::write(root.join("envs/prod/latest"), b"{}").unwrap();
        assert_eq!(read("envs/prod/latest"), Ok(Some(b"{}".to_vec())));
        let list = |prefix: &str| runtime.block_on(catalog.list(&key(prefix)));
        assert_eq!(list("envs/prod/withdrawn"), Ok(Vec::new()));
        std::fs::create_dir_all(root.join("envs/prod/withdrawn")).unwrap();
        for name in ["b.json", "a.json", ".staging"] {
            std::fs::write(root.join("envs/prod/withdrawn").join(name), b"{}").unwrap();
        }
        let markers = [
            key("envs/prod/withdrawn/a.json"),
            key("envs/prod/withdrawn/b.json"),
        ];
        assert_eq!(list("envs/prod/withdrawn"), Ok(markers.to_vec()));
        std::fs::remove_dir_all(&root).unwrap();
        assert_eq!(read("envs/prod/latest"), Err(StoreError::Unavailable));
        assert_eq!(list("envs/prod/withdrawn"), Err(StoreError::Unavailable));
    }
}
