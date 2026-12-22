//! `[mergus]`: where Mergus publishes, reached through `[storage.s3]` (SES-6.2, OPS-2.1).
//!
//! In 0.3.0 `mergus.catalog_url`, `mergus.credentials`, `mergus.environment`,
//! `storage.s3.endpoint`, `storage.s3.region` and `secrets.directory`, which holds the
//! credentials, are required (ADM-2.9). From 0.4.0 the pointer is read every
//! `sessions.publication_poll_seconds`, 30 by default (SES-6.1).

use std::time::Duration;

use accipiter_session::MergusEnvironment;
use accipiter_storage::mergus::CatalogLocation;
use accipiter_storage::places::{DeclarationFault, S3Endpoint, Transport};
use accipiter_storage::secrets::SecretReference;
use toml::{Table, Value};

use super::form::{development_mode, table_at};
use super::merged::Found;
use super::problem::Problem;
use super::schema::SECRET_PREFIX;

/// The keys 0.3.0 requires for the Mergus catalog, as (table path, key) (ADM-2.9).
const REQUIRED: [(&[&str], &str); 6] = [
    (&["mergus"], "catalog_url"),
    (&["mergus"], "credentials"),
    (&["mergus"], "environment"),
    (&["storage", "s3"], "endpoint"),
    (&["storage", "s3"], "region"),
    (&["secrets"], "directory"),
];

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

/// The Mergus catalog of `[mergus]`, with the endpoint of `[storage.s3]`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MergusSettings {
    /// `mergus.catalog_url`: the catalog root.
    pub location: CatalogLocation,
    /// `mergus.credentials`: the secret of the read-only S3 credentials.
    pub credentials: SecretReference,
    /// `mergus.environment`: whose pointer is read.
    pub environment: MergusEnvironment,
    /// `[storage.s3]`: how the catalog is reached (OPS-2.1).
    pub endpoint: S3Endpoint,
    /// `sessions.publication_poll_seconds`: how often the pointer is read (SES-6.1).
    pub poll_interval: Duration,
}

/// Every missing key of [`REQUIRED`], reported on its dotted key with `required` (ADM-2.9).
pub fn form_findings(table: &Table, found: &mut Vec<Found>) {
    for (path, key) in REQUIRED {
        let section = path
            .iter()
            .try_fold(table, |table, name| table_at(table, name));
        if section.and_then(|section| section.get(key)).is_none() {
            found.push((format!("{}.{key}", path.join(".")), Problem::Required));
        }
    }
}

/// The settings of `[mergus]` and `[storage.s3]`, or `None` when a key is missing, which the
/// form check reports, or a value is outside its form, which is added to `found` as `value not
/// allowed`.
pub fn mergus(table: &Table, found: &mut Vec<Found>) -> Option<MergusSettings> {
    let section = table_at(table, "mergus");
    let text = |key: &str| {
        section
            .and_then(|section| section.get(key))
            .and_then(Value::as_str)
    };
    let location = text("catalog_url")
        .map(|url| allowed(CatalogLocation::from_url(url), "catalog_url", found));
    let credentials = text("credentials").map(|reference| {
        let name = reference
            .strip_prefix(SECRET_PREFIX)
            .and_then(SecretReference::named);
        allowed(name, "credentials", found)
    });
    let environment =
        text("environment").map(|name| allowed(MergusEnvironment::new(name), "environment", found));
    let endpoint = endpoint(table, found);
    let poll_interval = poll_interval(table, found);
    Some(MergusSettings {
        location: location??,
        credentials: credentials??,
        environment: environment??,
        endpoint: endpoint?,
        poll_interval: poll_interval?,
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

/// `[storage.s3]`, which the catalog is reached through: an HTTPS endpoint, or an HTTP one in
/// development mode, and a region (OPS-2.1). Without `path_style`, requests are
/// virtual-hosted, the S3 default.
fn endpoint(table: &Table, found: &mut Vec<Found>) -> Option<S3Endpoint> {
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
        (mergus(&table(text), &mut found), found)
    }

    fn keys(found: &[Found]) -> Vec<&str> {
        let mut keys: Vec<&str> = found.iter().map(|(key, _)| key.as_str()).collect();
        keys.sort_unstable();
        keys
    }

    #[test]
    fn adm_2_9_the_keys_of_the_mergus_catalog_are_required_in_0_3_0() {
        let mut found = Vec::new();
        form_findings(&Table::new(), &mut found);
        assert_eq!(
            keys(&found),
            [
                "mergus.catalog_url",
                "mergus.credentials",
                "mergus.environment",
                "secrets.directory",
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
        let parsed = read.unwrap();
        assert_eq!(parsed.location.bucket().as_str(), "mergus-catalog");
        assert_eq!(parsed.credentials.as_str(), "mergus_catalog_read");
        assert_eq!(parsed.environment.as_str(), "prod");
        assert_eq!(parsed.endpoint.endpoint(), "https://s3.test.example");
        assert!(parsed.endpoint.path_style());
        assert_eq!(parsed.poll_interval, Duration::from_secs(30));
        let (virtual_hosted, _) = settings(&format!(
            "{CATALOG}{}",
            S3.replace("path_style = true\n", "")
        ));
        assert!(!virtual_hosted.unwrap().endpoint.path_style());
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
}
