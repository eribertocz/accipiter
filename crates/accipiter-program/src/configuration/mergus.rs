//! `[mergus]`: where Mergus publishes (SES-6.2, OPS-2.1, ADM-10.13, ADM-10.14).
//!
//! The catalog is a bucket, reached through `[storage.s3]` with `mergus.credentials`, or a local
//! directory, `file:///<absolute path>` or the absolute path itself, without credentials. One of
//! two keys says where it is: `catalog_url`, or `location`, the place of Mergus, which holds the
//! catalog under `catalog/`. Without the section there is no catalog. `storage.s3.endpoint` and
//! `storage.s3.region` are required when the catalog or a place is a bucket (ADM-2.9, ADM-10.12).
//! From 0.4.0 the pointer is read every `sessions.publication_poll_seconds`, 30 by default
//! (SES-6.1).

use std::path::PathBuf;
use std::time::Duration;

use accipiter_session::MergusEnvironment;
use accipiter_storage::mergus::CatalogLocation;
use accipiter_storage::places::{DeclarationFault, S3Endpoint, Transport};
use accipiter_storage::secrets::SecretReference;
use toml::{Table, Value};

use super::defaults::MERGUS_ENVIRONMENT;
use super::form::{development_mode, table_at};
use super::merged::Found;
use super::problem::Problem;
use super::secret_files::secret_reference;
use super::startup::local_directory;

/// The keys of `[storage.s3]` a bucket requires (ADM-2.9).
const ENDPOINT_KEYS: [&str; 2] = ["endpoint", "region"];

/// The sections of `[storage]` whose `url` may be a bucket.
const BUCKET_SECTIONS: [&str; 4] = ["durable", "seals", "work", "seals_copy"];

/// Where Mergus writes its catalog, under its place (ADM-10.14).
const CATALOG_OF_MERGUS: &str = "catalog";

/// `sessions.publication_poll_seconds` when it is absent (SES-6.1) **[Default]**.
const DEFAULT_POLL_SECONDS: u64 = 30;

/// The keys of the Mergus catalog every configuration of 0.3.0 declares (ADM-2.9), for tests.
#[cfg(test)]
pub const MERGUS_CATALOG: &str = "\n[mergus]\ncatalog_url = \"s3://mergus-catalog\"\n\
                                  credentials = \"secret:mergus_catalog_read\"\n\
                                  environment = \"prod\"\n\n[storage.s3]\n\
                                  endpoint = \"https://127.0.0.1:9\"\nregion = \"us-east-1\"\n\
                                  path_style = true\n\n[secrets]\n\
                                  directory = \"/run/secrets/accipiter\"\n";

/// Where the Mergus catalog is.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CatalogDeclaration {
    /// A bucket.
    Bucket {
        /// The catalog root.
        location: CatalogLocation,
        /// `mergus.credentials`: the secret of the read-only S3 credentials.
        credentials: SecretReference,
        /// `[storage.s3]`: how the catalog is reached (OPS-2.1).
        endpoint: S3Endpoint,
    },
    /// The local directory that is the catalog root (ADM-10.13).
    Directory(PathBuf),
}

/// The settings of `[mergus]`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MergusSettings {
    /// Where the catalog is; `None` without the section (ADM-10.13).
    pub catalog: Option<CatalogDeclaration>,
    /// `mergus.environment`: whose pointer is read.
    pub environment: MergusEnvironment,
    /// `sessions.publication_poll_seconds`: how often the pointer is read (SES-6.1).
    pub poll_interval: Duration,
}

/// The text at `key` of `section`.
fn text<'a>(section: &'a Table, key: &str) -> Option<&'a str> {
    section.get(key).and_then(Value::as_str)
}

/// The key of `[mergus]` that says where the catalog is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum CatalogKey {
    /// `catalog_url`: the catalog root itself (ADM-10.13).
    Url,
    /// `location`: the place of Mergus, which holds the catalog root (ADM-10.14).
    Location,
}

impl CatalogKey {
    /// The key `section`, `[mergus]`, gives; `catalog_url` when it gives both or neither, which
    /// the form check reports.
    fn of(section: &Table) -> Self {
        let location = Self::Location.name();
        if section.contains_key(location) && !section.contains_key(Self::Url.name()) {
            Self::Location
        } else {
            Self::Url
        }
    }

    /// The name of the key.
    const fn name(self) -> &'static str {
        match self {
            Self::Url => "catalog_url",
            Self::Location => "location",
        }
    }

    /// The catalog root in the local directory `url`.
    fn directory(self, url: &str) -> Option<PathBuf> {
        let given = local_directory(url)?;
        Some(match self {
            Self::Url => given,
            Self::Location => given.join(CATALOG_OF_MERGUS),
        })
    }

    /// The catalog root in the bucket of `url`.
    fn bucket(self, url: &str) -> Option<CatalogLocation> {
        let given = CatalogLocation::from_url(url)?;
        match self {
            Self::Url => Some(given),
            Self::Location => {
                let place = url.trim_end_matches('/');
                CatalogLocation::from_url(&format!("{place}/{CATALOG_OF_MERGUS}"))
            }
        }
    }
}

/// Whether `url` is meant as a local directory, well formed or not.
fn is_local(url: &str) -> bool {
    url.starts_with("file:") || local_directory(url).is_some()
}

/// Every missing key of `[mergus]`, when the section is present, and of `[storage.s3]`, when a
/// bucket is declared, reported on its dotted key with `required` (ADM-2.9); a local directory
/// takes no credentials (ADM-10.13), and only one key says where the catalog is (ADM-10.14).
pub fn form_findings(table: &Table, found: &mut Vec<Found>) {
    if let Some(section) = table_at(table, "mergus") {
        let mut report = |key: &str, problem| found.push((format!("mergus.{key}"), problem));
        let local = text(section, CatalogKey::of(section).name()).is_some_and(is_local);
        let given = |key: CatalogKey| section.contains_key(key.name());
        match (given(CatalogKey::Url), given(CatalogKey::Location)) {
            (true, true) => report(CatalogKey::Location.name(), Problem::ValueNotAllowed),
            (false, false) => report(CatalogKey::Url.name(), Problem::Required),
            _ => {}
        }
        match (section.contains_key("credentials"), local) {
            (false, false) => report("credentials", Problem::Required),
            (true, true) => report("credentials", Problem::ValueNotAllowed),
            _ => {}
        }
    }
    if declares_bucket(table) {
        let storage = table_at(table, "storage");
        let section = storage.and_then(|storage| table_at(storage, "s3"));
        for key in ENDPOINT_KEYS {
            if section.is_none_or(|section| !section.contains_key(key)) {
                found.push((format!("storage.s3.{key}"), Problem::Required));
            }
        }
    }
}

/// Whether the catalog or a place is a bucket, which `[storage.s3]` reaches (OPS-2.1).
fn declares_bucket(table: &Table) -> bool {
    let is_bucket = |section: Option<&Table>, key| {
        section
            .and_then(|section| text(section, key))
            .is_some_and(|url| url.starts_with("s3://"))
    };
    let storage = table_at(table, "storage");
    let mergus = table_at(table, "mergus");
    mergus.is_some_and(|section| is_bucket(mergus, CatalogKey::of(section).name()))
        || BUCKET_SECTIONS
            .iter()
            .any(|name| is_bucket(storage.and_then(|storage| table_at(storage, name)), "url"))
}

/// The settings of `[mergus]`, with the `endpoint` of `[storage.s3]`, or `None` when a key is
/// missing, which the form check reports, or a value is outside its form, which is added to
/// `found` as `value not allowed`.
pub fn mergus(
    table: &Table,
    endpoint: Option<&S3Endpoint>,
    found: &mut Vec<Found>,
) -> Option<MergusSettings> {
    let poll_interval = poll_interval(table, found);
    let Some(section) = table_at(table, "mergus") else {
        return Some(MergusSettings {
            catalog: None,
            environment: MergusEnvironment::new(MERGUS_ENVIRONMENT)?,
            poll_interval: poll_interval?,
        });
    };
    let environment = text(section, "environment")
        .map(|name| allowed(MergusEnvironment::new(name), "environment", found));
    let catalog = catalog(section, endpoint, found);
    Some(MergusSettings {
        catalog: Some(catalog?),
        environment: environment??,
        poll_interval: poll_interval?,
    })
}

/// Where the catalog of `section`, `[mergus]`, is.
fn catalog(
    section: &Table,
    endpoint: Option<&S3Endpoint>,
    found: &mut Vec<Found>,
) -> Option<CatalogDeclaration> {
    let key = CatalogKey::of(section);
    let url = text(section, key.name())?;
    if is_local(url) {
        let directory = allowed(key.directory(url), key.name(), found)?;
        return Some(CatalogDeclaration::Directory(directory));
    }
    let location = allowed(key.bucket(url), key.name(), found);
    let credentials = text(section, "credentials")
        .map(|reference| allowed(secret_reference(reference), "credentials", found));
    Some(CatalogDeclaration::Bucket {
        location: location?,
        credentials: credentials??,
        endpoint: endpoint?.clone(),
    })
}

/// `sessions.publication_poll_seconds`: a whole number of seconds of at least 1, 30 when absent
/// (SES-6.1); an integer below 1 is not allowed, and a value of another type is reported by the
/// schema (ADM-2.11).
fn poll_interval(table: &Table, found: &mut Vec<Found>) -> Option<Duration> {
    let Some(value) = table_at(table, "sessions").and_then(|sessions| sessions.get(POLL_KEY))
    else {
        return Some(Duration::from_secs(DEFAULT_POLL_SECONDS));
    };
    let seconds = u64::try_from(value.as_integer()?)
        .ok()
        .filter(|seconds| *seconds >= 1);
    if seconds.is_none() {
        found.push((format!("sessions.{POLL_KEY}"), Problem::ValueNotAllowed));
    }
    seconds.map(Duration::from_secs)
}

/// The key of the interval between two reads of the pointer.
const POLL_KEY: &str = "publication_poll_seconds";

/// `value`; `None` is a value not allowed at `mergus.<key>`.
fn allowed<T>(value: Option<T>, key: &str, found: &mut Vec<Found>) -> Option<T> {
    if value.is_none() {
        found.push((format!("mergus.{key}"), Problem::ValueNotAllowed));
    }
    value
}

/// `[storage.s3]`, which the buckets are reached through: an HTTPS endpoint, or an HTTP one in
/// development mode, and a region (OPS-2.1); `None` without them. Without `path_style`, requests are
/// virtual-hosted, the S3 default.
pub fn endpoint(table: &Table, found: &mut Vec<Found>) -> Option<S3Endpoint> {
    let section = table_at(table, "storage").and_then(|storage| table_at(storage, "s3"))?;
    let endpoint = section.get("endpoint").and_then(Value::as_str)?;
    let region = section.get("region").and_then(Value::as_str)?;
    let path_style = section
        .get("path_style")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    let transport = if development_mode(table) {
        Transport::DevelopmentAllowsHttp
    } else {
        Transport::HttpsOnly
    };
    S3Endpoint::new(endpoint, region, path_style, transport)
        .map_err(|fault| {
            let key = match fault {
                DeclarationFault::RegionEmpty => "storage.s3.region",
                DeclarationFault::EndpointNotAllowed | DeclarationFault::S3EndpointMissing => {
                    "storage.s3.endpoint"
                }
            };
            found.push((key.to_owned(), Problem::ValueNotAllowed));
        })
        .ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    const CATALOG: &str = "[mergus]\ncatalog_url = \"s3://mergus-catalog\"\n\
        credentials = \"secret:mergus_catalog_read\"\nenvironment = \"prod\"\n\
        [secrets]\ndirectory = \"/run/secrets/accipiter\"\n";

    const S3: &str = "[storage.s3]\nendpoint = \"https://s3.test.example\"\n\
        region = \"us-east-1\"\npath_style = true\n";

    fn table(text: &str) -> Table {
        toml::from_str(text).unwrap()
    }

    fn settings(text: &str) -> (Option<MergusSettings>, Vec<Found>) {
        let mut found = Vec::new();
        let table = table(text);
        let endpoint = endpoint(&table, &mut found);
        (mergus(&table, endpoint.as_ref(), &mut found), found)
    }

    fn keys(found: &[Found]) -> Vec<&str> {
        let mut keys: Vec<&str> = found.iter().map(|(key, _)| key.as_str()).collect();
        keys.sort_unstable();
        keys
    }

    /// Where a catalog that is a bucket is, its credentials and its endpoint.
    fn bucket(settings: Option<MergusSettings>) -> (CatalogLocation, SecretReference, S3Endpoint) {
        match settings.unwrap().catalog {
            Some(CatalogDeclaration::Bucket {
                location,
                credentials,
                endpoint,
            }) => (location, credentials, endpoint),
            other => panic!("the catalog is a bucket: {other:?}"),
        }
    }

    #[test]
    fn adm_2_9c_the_keys_of_a_catalog_in_a_bucket_are_required() {
        let mut found = Vec::new();
        form_findings(
            &table("[mergus]\ncatalog_url = \"s3://mergus-catalog\"\n"),
            &mut found,
        );
        assert_eq!(
            keys(&found),
            [
                "mergus.credentials",
                "storage.s3.endpoint",
                "storage.s3.region"
            ]
        );
        assert!(
            found
                .iter()
                .all(|(_, problem)| *problem == Problem::Required)
        );
        let mut found = Vec::new();
        form_findings(&table(&format!("{CATALOG}{S3}")), &mut found);
        assert_eq!(found, Vec::new());
        let mut found = Vec::new();
        let without_path_style = S3.replace("path_style = true\n", "");
        form_findings(
            &table(&format!("{CATALOG}{without_path_style}")),
            &mut found,
        );
        assert_eq!(found, Vec::new());
    }

    #[test]
    fn ses_6_2_the_catalog_is_read_from_mergus_through_storage_s3() {
        let (read, found) = settings(&format!("{CATALOG}{S3}"));
        assert_eq!(found, Vec::new());
        let parsed = read.clone().unwrap();
        assert_eq!(parsed.environment.as_str(), "prod");
        assert_eq!(parsed.poll_interval, Duration::from_secs(30));
        let (location, credentials, endpoint) = bucket(read);
        assert_eq!(location.bucket().as_str(), "mergus-catalog");
        assert_eq!(credentials.as_str(), "mergus_catalog_read");
        assert_eq!(endpoint.endpoint(), "https://s3.test.example");
        assert!(endpoint.path_style());
        let (virtual_hosted, _) = settings(&format!(
            "{CATALOG}{}",
            S3.replace("path_style = true\n", "")
        ));
        assert!(!bucket(virtual_hosted).2.path_style());
    }

    #[test]
    fn ses_6_1_the_pointer_is_read_every_publication_poll_seconds() {
        let (read, found) = settings(&format!(
            "{CATALOG}{S3}[sessions]\npublication_poll_seconds = 5\n"
        ));
        assert_eq!(found, Vec::new());
        assert_eq!(read.unwrap().poll_interval, Duration::from_secs(5));
        for value in ["0", "-1"] {
            let (read, found) = settings(&format!(
                "{CATALOG}{S3}[sessions]\npublication_poll_seconds = {value}\n"
            ));
            assert_eq!(read, None, "{value}");
            assert_eq!(
                found,
                [(
                    "sessions.publication_poll_seconds".to_owned(),
                    Problem::ValueNotAllowed
                )],
                "{value}"
            );
        }
    }

    #[test]
    fn ses_6_2_values_outside_their_form_are_not_allowed() {
        let (settings, found) = settings(
            "[mergus]\ncatalog_url = \"https://mergus\"\ncredentials = \"secret:a/b\"\n\
             environment = \"a/b\"\n[storage.s3]\nendpoint = \"http://s3.test.example\"\n\
             region = \"\"\npath_style = false\n",
        );
        assert_eq!(settings, None);
        assert_eq!(
            keys(&found),
            [
                "mergus.catalog_url",
                "mergus.credentials",
                "mergus.environment",
                "storage.s3.endpoint"
            ]
        );
        assert!(
            found
                .iter()
                .all(|(_, problem)| *problem == Problem::ValueNotAllowed)
        );
    }

    #[test]
    fn ses_6_2_an_http_endpoint_is_allowed_in_development_mode_only() {
        let text = format!(
            "{CATALOG}[storage.s3]\nendpoint = \"http://127.0.0.1:7070\"\nregion = \"us-east-1\"\n"
        );
        assert_eq!(keys(&settings(&text).1), ["storage.s3.endpoint"]);
        let development = format!("{text}[identity]\ndev_issuer = true\n");
        let (settings, found) = settings(&development);
        assert_eq!(found, Vec::new());
        assert!(settings.is_some());
    }

    #[test]
    fn adm_10_13_the_catalog_is_a_local_directory_or_absent() {
        let root = if cfg!(windows) { "C:/m" } else { "/m" };
        for url in [
            root.to_owned(),
            format!("file:///{}", root.trim_start_matches('/')),
        ] {
            let text = format!("[mergus]\ncatalog_url = \"{url}\"\nenvironment = \"prod\"\n");
            let mut required = Vec::new();
            form_findings(&table(&text), &mut required);
            assert_eq!(required, Vec::new());
            let (read, found) = settings(&text);
            assert_eq!(found, Vec::new());
            let expected = CatalogDeclaration::Directory(PathBuf::from(root));
            assert_eq!(read.unwrap().catalog, Some(expected));
        }
        let (relative, found) = settings("[mergus]\ncatalog_url = \"file://m\"\n");
        assert_eq!(relative, None);
        assert_eq!(keys(&found), ["mergus.catalog_url"]);
        let mut found = Vec::new();
        form_findings(&Table::new(), &mut found);
        assert_eq!(found, Vec::new());
        assert_eq!(settings("").0.unwrap().catalog, None);
    }

    /// The findings of the form and of the values of `text`, and its settings.
    fn read(text: &str) -> (Option<MergusSettings>, Vec<Found>) {
        let mut found = Vec::new();
        form_findings(&table(text), &mut found);
        let (settings, values) = settings(text);
        found.extend(values);
        (settings, found)
    }

    // Covers: behavior/admin/delivery.md#22
    #[test]
    fn adm_10_14_the_location_of_mergus_gives_the_catalog_under_it() {
        let root = if cfg!(windows) {
            "C:/srv/gold"
        } else {
            "/srv/gold"
        };
        let address = format!("file:///{}", root.trim_start_matches('/'));
        let secret = "credentials = \"secret:mergus_catalog_read\"\n";
        for (place, credentials) in [
            (root, ""),
            (address.as_str(), ""),
            ("s3://gold", secret),
            ("s3://gold/mergus", secret),
        ] {
            let of = |key: &str, url: &str| {
                read(&format!(
                    "[mergus]\n{key} = \"{url}\"\n{credentials}environment = \"prod\"\n{S3}"
                ))
            };
            let expected = of("catalog_url", &format!("{place}/catalog"));
            assert_eq!(expected.1, Vec::new(), "{place}");
            assert!(expected.0.is_some(), "{place}");
            assert_eq!(of("location", place), expected);
            assert_eq!(of("location", &format!("{place}/")), expected);
        }
    }

    #[test]
    fn adm_10_14_the_location_has_the_checks_of_the_catalog_url() {
        for url in ["s3://", "s3:///", "file://m", "relative", "https://mergus"] {
            let credentials = if is_local(url) {
                ""
            } else {
                "credentials = \"secret:mergus_catalog_read\"\n"
            };
            let of = |key: &str| {
                read(&format!(
                    "[mergus]\n{key} = \"{url}\"\n{credentials}environment = \"prod\"\n{S3}"
                ))
            };
            let refused = [("mergus.location".to_owned(), Problem::ValueNotAllowed)];
            assert_eq!(of("location"), (None, refused.to_vec()), "{url}");
            assert_eq!(keys(&of("catalog_url").1), ["mergus.catalog_url"], "{url}");
        }
        let bucket = "[mergus]\nlocation = \"s3://gold\"\nenvironment = \"prod\"\n";
        let required = [
            "mergus.credentials",
            "storage.s3.endpoint",
            "storage.s3.region",
        ];
        assert_eq!(keys(&read(bucket).1), required);
    }

    // Covers: behavior/admin/delivery.md#23
    #[test]
    fn adm_10_14_exactly_one_key_says_where_the_catalog_is() {
        let both = format!("{CATALOG}{S3}").replacen(
            "[mergus]\n",
            "[mergus]\nlocation = \"s3://gold\"\n",
            1,
        );
        let refused = [("mergus.location".to_owned(), Problem::ValueNotAllowed)];
        assert_eq!(read(&both).1, refused);
        let neither =
            format!("{CATALOG}{S3}").replacen("catalog_url = \"s3://mergus-catalog\"\n", "", 1);
        let required = [("mergus.catalog_url".to_owned(), Problem::Required)];
        assert_eq!(read(&neither).1, required);
    }
}
