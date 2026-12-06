//! `[mergus]`: where Mergus publishes, reached through `[storage.s3]` (SES-6.2, OPS-2.1).
//!
//! Without `[mergus]` no catalog is configured: Accipiter starts, records the alarm of a
//! publication that cannot be adopted, and offers none (SES-6.2). With it, its three keys and
//! `[storage.s3]` are required, and its credentials are read from `secrets.directory`.

use accipiter_session::MergusEnvironment;
use accipiter_storage::mergus::CatalogLocation;
use accipiter_storage::places::{DeclarationFault, S3Endpoint, Transport};
use accipiter_storage::secrets::SecretName;
use toml::{Table, Value};

use super::form::{development_mode, table_at};
use super::merged::Found;
use super::problem::Problem;
use super::schema::SECRET_PREFIX;

/// The Mergus catalog of `[mergus]`, with the endpoint of `[storage.s3]`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MergusSettings {
    /// `mergus.catalog_url`: the catalog root.
    pub location: CatalogLocation,
    /// `mergus.credentials`: the secret of the read-only S3 credentials.
    pub credentials: SecretName,
    /// `mergus.environment`: whose pointer is read.
    pub environment: MergusEnvironment,
    /// `[storage.s3]`: how the catalog is reached (OPS-2.1).
    pub endpoint: S3Endpoint,
}

/// The settings of `[mergus]`, or `None` when it is absent or has a problem, which is added to
/// `found`.
pub fn mergus(table: &Table, found: &mut Vec<Found>) -> Option<MergusSettings> {
    let section = table_at(table, "mergus")?;
    let location = required(section, "catalog_url", found)
        .and_then(|url| allowed(CatalogLocation::from_url(url), "catalog_url", found));
    let credentials = required(section, "credentials", found).and_then(|reference| {
        let name = reference
            .strip_prefix(SECRET_PREFIX)
            .and_then(SecretName::new);
        allowed(name, "credentials", found)
    });
    let environment = required(section, "environment", found)
        .and_then(|name| allowed(MergusEnvironment::new(name), "environment", found));
    let endpoint = endpoint(table, found);
    Some(MergusSettings {
        location: location?,
        credentials: credentials?,
        environment: environment?,
        endpoint: endpoint?,
    })
}

/// The string at `mergus.<key>`; a missing key is `required`.
fn required<'a>(section: &'a Table, key: &str, found: &mut Vec<Found>) -> Option<&'a str> {
    let value = section.get(key).and_then(Value::as_str);
    if value.is_none() {
        found.push((format!("mergus.{key}"), Problem::Required));
    }
    value
}

/// `value`; `None` is a value not allowed at `mergus.<key>`.
fn allowed<T>(value: Option<T>, key: &str, found: &mut Vec<Found>) -> Option<T> {
    if value.is_none() {
        found.push((format!("mergus.{key}"), Problem::ValueNotAllowed));
    }
    value
}

/// `[storage.s3]`, which the catalog is reached through: every key required, and an HTTPS
/// endpoint, or an HTTP one in development mode (OPS-2.1).
fn endpoint(table: &Table, found: &mut Vec<Found>) -> Option<S3Endpoint> {
    let section = table_at(table, "storage").and_then(|storage| table_at(storage, "s3"));
    let Some(section) = section else {
        found.push(("storage.s3".to_owned(), Problem::Required));
        return None;
    };
    let endpoint = section.get("endpoint").and_then(Value::as_str);
    let region = section.get("region").and_then(Value::as_str);
    let path_style = section.get("path_style").and_then(Value::as_bool);
    for (key, present) in [
        ("endpoint", endpoint.is_some()),
        ("region", region.is_some()),
        ("path_style", path_style.is_some()),
    ] {
        if !present {
            found.push((format!("storage.s3.{key}"), Problem::Required));
        }
    }
    let transport = if development_mode(table) {
        Transport::DevelopmentAllowsHttp
    } else {
        Transport::HttpsOnly
    };
    S3Endpoint::new(endpoint?, region?, path_style?, transport)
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

    const S3: &str = "[storage.s3]\nendpoint = \"https://s3.test.example\"\n\
        region = \"us-east-1\"\npath_style = true\n";

    fn settings(text: &str) -> (Option<MergusSettings>, Vec<Found>) {
        let table: Table = toml::from_str(text).unwrap();
        let mut found = Vec::new();
        (mergus(&table, &mut found), found)
    }

    fn keys(found: &[Found]) -> Vec<&str> {
        let mut keys: Vec<&str> = found.iter().map(|(key, _)| key.as_str()).collect();
        keys.sort_unstable();
        keys
    }

    #[test]
    fn ses_6_2_without_mergus_no_catalog_is_configured() {
        assert_eq!(settings(S3), (None, Vec::new()));
    }

    #[test]
    fn ses_6_2_the_catalog_is_read_from_mergus_through_storage_s3() {
        let (settings, found) = settings(&format!(
            "[mergus]\ncatalog_url = \"s3://mergus-catalog\"\n\
             credentials = \"secret:mergus_catalog_read\"\nenvironment = \"prod\"\n{S3}"
        ));
        assert_eq!(found, Vec::new());
        let settings = settings.unwrap();
        assert_eq!(settings.location.bucket().as_str(), "mergus-catalog");
        assert_eq!(settings.credentials.as_str(), "mergus_catalog_read");
        assert_eq!(settings.environment.as_str(), "prod");
        assert_eq!(settings.endpoint.endpoint(), "https://s3.test.example");
    }

    #[test]
    fn ses_6_2_each_key_of_mergus_and_storage_s3_is_required() {
        let (settings, found) = settings("[mergus]\n");
        assert_eq!(settings, None);
        assert_eq!(
            keys(&found),
            [
                "mergus.catalog_url",
                "mergus.credentials",
                "mergus.environment",
                "storage.s3"
            ]
        );
        assert!(
            found
                .iter()
                .all(|(_, problem)| *problem == Problem::Required)
        );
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
        let text = "[mergus]\ncatalog_url = \"s3://mergus-catalog\"\n\
            credentials = \"secret:mergus_catalog_read\"\nenvironment = \"prod\"\n\
            [storage.s3]\nendpoint = \"http://127.0.0.1:7070\"\nregion = \"us-east-1\"\n\
            path_style = true\n";
        assert_eq!(keys(&settings(text).1), ["storage.s3.endpoint"]);
        let development = format!("{text}[identity]\ndev_issuer = true\n");
        let (settings, found) = settings(&development);
        assert_eq!(found, Vec::new());
        assert!(settings.is_some());
    }
}
