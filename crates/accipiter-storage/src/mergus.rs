//! The Mergus catalog: the place where Mergus publishes, which Accipiter only reads (SES-6.6).
//!
//! It is reached through `[storage.s3]`, like Accipiter's own places (OPS-2.1), with the
//! credentials of `mergus.credentials`. It is not one of Accipiter's places: it has no size cap
//! and is never written (OPS-2.6 and OPS-2.7 do not apply to it).

use std::fmt;
use std::sync::Arc;

use accipiter_ports::{Clock, ObjectKey, ReadOnlyStore, StoreError};

use crate::places::{BucketName, S3Endpoint};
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
            assert_eq!(
                nested.object(&key("envs/prod/latest")),
                "gold/catalog/envs/prod/latest"
            );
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
}
