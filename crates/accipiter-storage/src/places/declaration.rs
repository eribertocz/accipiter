//! The declaration of the places (OPS-2.1): where each one is and its size cap.

use std::fmt;
use std::path::PathBuf;

use crate::secrets::SecretReference;

use super::cap::MaxBytes;

/// The four declared places (OPS-2). The secrets place is the secrets directory (OPS-4.1).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum PlaceKind {
    /// The durable place: audit log, receipts, models and marks.
    Durable,
    /// The seals place: the seals of the audit log.
    Seals,
    /// The work place: shared cache tier, jobs, exports and closed tickets.
    Work,
    /// The local temporary disk: temporary directories of the executors and client spools.
    LocalTemporary,
    /// The copy of the seals outside the computer, when declared (OPS-2.12).
    SealsCopy,
}

impl PlaceKind {
    /// The name of the place as the configuration writes it (`storage.<name>`).
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Durable => "durable",
            Self::Seals => "seals",
            Self::Work => "work",
            Self::LocalTemporary => "local_temp",
            Self::SealsCopy => "seals_copy",
        }
    }
}

impl fmt::Display for PlaceKind {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(self.name())
    }
}

/// The name of a bucket: non-empty, without `/`, whitespace or control characters.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct BucketName(String);

impl BucketName {
    /// The bucket `text`, or `None` when it is not a bucket name.
    #[must_use]
    pub fn new(text: &str) -> Option<Self> {
        let valid = !text.is_empty()
            && !text.chars().any(|character| {
                character == '/' || character.is_whitespace() || character.is_control()
            });
        valid.then(|| Self(text.to_owned()))
    }

    /// The bucket of the URL `s3://<bucket>` (OPS-2.1), or `None` for any other text.
    #[must_use]
    pub fn from_url(url: &str) -> Option<Self> {
        Self::new(url.strip_prefix("s3://")?)
    }

    /// The name as text.
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

/// The directory of the URL `file:///<absolute path>` of a local place (OPS-2.8), or `None`
/// for any other text, a relative path included. On Windows the path starts with a drive
/// letter: `file:///C:/data/accipiter`.
#[must_use]
pub fn local_path_from_url(url: &str) -> Option<PathBuf> {
    let rest = url.strip_prefix("file://")?;
    let text = if cfg!(windows) {
        rest.strip_prefix('/')?
    } else {
        rest
    };
    let path = PathBuf::from(text);
    (!text.is_empty() && path.is_absolute()).then_some(path)
}

/// Where a place is.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PlaceLocation {
    /// A bucket reached through `[storage.s3]`, with the credentials of this place (OPS-2.1).
    S3 {
        /// The bucket.
        bucket: BucketName,
        /// The secret that holds the S3 credentials of this place (OPS-4.1a).
        credentials: SecretReference,
    },
    /// A local directory, which must exist: `file:///<absolute path>` (OPS-2.8).
    Local {
        /// The directory.
        path: PathBuf,
    },
}

/// One place of the configuration: where it is and its size cap (OPS-2.1, OPS-2.6).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PlaceDeclaration {
    /// Where the place is.
    pub location: PlaceLocation,
    /// The size cap of the place.
    pub max_bytes: MaxBytes,
}

/// Whether plain HTTP is allowed for the S3 endpoint (OPS-2.1).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Transport {
    /// HTTPS only.
    HttpsOnly,
    /// HTTPS or HTTP: development mode only.
    DevelopmentAllowsHttp,
}

/// How every `s3://` place is reached: `[storage.s3]` (OPS-2.1).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct S3Endpoint {
    endpoint: String,
    region: String,
    path_style: bool,
}

/// Why a declaration cannot be opened. Its code is `ACC_ADM_CONFIG_INVALID`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DeclarationFault {
    /// The endpoint is not an HTTPS address, or not HTTP in development mode.
    EndpointNotAllowed,
    /// The region is empty.
    RegionEmpty,
    /// An `s3://` place is declared without `[storage.s3]`.
    S3EndpointMissing,
}

impl fmt::Display for DeclarationFault {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(match self {
            Self::EndpointNotAllowed => "storage.s3.endpoint must be an HTTPS address",
            Self::RegionEmpty => "storage.s3.region is empty",
            Self::S3EndpointMissing => "an s3:// place needs [storage.s3]",
        })
    }
}

impl S3Endpoint {
    /// The endpoint at `endpoint`, in `region`, with path-style addressing when `path_style`.
    ///
    /// # Errors
    ///
    /// [`DeclarationFault::EndpointNotAllowed`] when `endpoint` is not `https://…`, or not
    /// `http://…` with [`Transport::DevelopmentAllowsHttp`]; [`DeclarationFault::RegionEmpty`]
    /// when `region` is empty.
    pub fn new(
        endpoint: &str,
        region: &str,
        path_style: bool,
        transport: Transport,
    ) -> Result<Self, DeclarationFault> {
        let secure = endpoint.len() > "https://".len() && endpoint.starts_with("https://");
        let development = transport == Transport::DevelopmentAllowsHttp
            && endpoint.len() > "http://".len()
            && endpoint.starts_with("http://");
        if !secure && !development {
            return Err(DeclarationFault::EndpointNotAllowed);
        }
        if region.is_empty() {
            return Err(DeclarationFault::RegionEmpty);
        }
        Ok(Self {
            endpoint: endpoint.to_owned(),
            region: region.to_owned(),
            path_style,
        })
    }

    /// The address of the endpoint.
    #[must_use]
    pub fn endpoint(&self) -> &str {
        &self.endpoint
    }

    /// The region.
    #[must_use]
    pub fn region(&self) -> &str {
        &self.region
    }

    /// Whether requests use path-style addressing.
    #[must_use]
    pub const fn path_style(&self) -> bool {
        self.path_style
    }

    /// Whether the endpoint is plain HTTP, which only development mode admits.
    pub(crate) fn is_http(&self) -> bool {
        self.endpoint.starts_with("http://")
    }
}

/// Every place of the configuration (OPS-2.1): `[storage.*]`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StorageDeclaration {
    /// `[storage.s3]`, required when any place is `s3://`.
    pub s3: Option<S3Endpoint>,
    /// `[storage.durable]`.
    pub durable: PlaceDeclaration,
    /// `[storage.durable_expiry].credentials`: the secret of the credential of the expiry of the
    /// audit log over the durable bucket, the only one that deletes there (OPS-2.2, AUD-9.9).
    /// Unused for a local durable place.
    pub durable_expiry: Option<SecretReference>,
    /// `[storage.seals]`.
    pub seals: PlaceDeclaration,
    /// `[storage.work]`.
    pub work: PlaceDeclaration,
    /// `[storage.local_temp]`: always a local directory.
    pub local_temporary: LocalDeclaration,
    /// `[storage.seals_copy]`, the copy of the seals, when declared (OPS-2.12).
    pub seals_copy: Option<PlaceDeclaration>,
}

/// A place that is always a local directory: `[storage.local_temp]`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LocalDeclaration {
    /// The directory, which must exist.
    pub path: PathBuf,
    /// The size cap of the place.
    pub max_bytes: MaxBytes,
}

impl StorageDeclaration {
    /// Each place with its kind, in the order durable, seals, work, local temporary disk.
    pub(super) fn places(&self) -> [(PlaceKind, PlaceDeclaration); 4] {
        [
            (PlaceKind::Durable, self.durable.clone()),
            (PlaceKind::Seals, self.seals.clone()),
            (PlaceKind::Work, self.work.clone()),
            (
                PlaceKind::LocalTemporary,
                PlaceDeclaration {
                    location: PlaceLocation::Local {
                        path: self.local_temporary.path.clone(),
                    },
                    max_bytes: self.local_temporary.max_bytes,
                },
            ),
        ]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ops_2_8_a_local_place_is_a_file_url_with_an_absolute_path() {
        let absolute = if cfg!(windows) {
            ("file:///C:/data/durable", "C:/data/durable")
        } else {
            ("file:///data/durable", "/data/durable")
        };
        assert_eq!(
            local_path_from_url(absolute.0),
            Some(PathBuf::from(absolute.1))
        );
        for url in [
            "file://data/durable",
            "file://",
            "/data/durable",
            "s3://durable",
        ] {
            assert_eq!(local_path_from_url(url), None, "{url}");
        }
    }

    #[test]
    fn ops_2_1_the_s3_endpoint_is_https_outside_development_mode() {
        let https = S3Endpoint::new(
            "https://s3.company.example",
            "us-east-1",
            true,
            Transport::HttpsOnly,
        )
        .unwrap();
        assert_eq!(https.endpoint(), "https://s3.company.example");
        assert!(https.path_style());
        assert_eq!(
            S3Endpoint::new(
                "http://s3.company.example",
                "us-east-1",
                true,
                Transport::HttpsOnly
            ),
            Err(DeclarationFault::EndpointNotAllowed)
        );
        assert!(
            S3Endpoint::new(
                "http://127.0.0.1:9000",
                "us-east-1",
                false,
                Transport::DevelopmentAllowsHttp
            )
            .is_ok()
        );
        assert_eq!(
            S3Endpoint::new(
                "s3.company.example",
                "us-east-1",
                true,
                Transport::DevelopmentAllowsHttp
            ),
            Err(DeclarationFault::EndpointNotAllowed)
        );
        assert_eq!(
            S3Endpoint::new("https://s3.company.example", "", true, Transport::HttpsOnly),
            Err(DeclarationFault::RegionEmpty)
        );
    }
}
