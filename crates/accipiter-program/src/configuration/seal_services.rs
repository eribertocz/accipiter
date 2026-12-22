//! What follows the seals: `[storage.seals_copy]`, the copy of the seals (OPS-2.12), and
//! `[[audit.timestamps]]`, the time-stamp services (AUD-7.5).
//!
//! `[storage.seals_copy]` is optional; when present it is a place like the others: `url` and
//! `max_bytes` are required, `credentials` is required for an `s3://` copy and refused for a
//! `file://` one (OPS-2.8). `[[audit.timestamps]]` holds at most two entries, each with a
//! `name` of 1 to 64 characters among `a`-`z`, `0`-`9`, `_` and `-` that no other entry has, an
//! `https://` `url` (`http://` only in development mode) and the secret of its `certificate`.
//! Anything else is `value not allowed` on the key at fault (AUD-7.5, ADM-2.11).

use std::collections::BTreeSet;

use accipiter_audit::ServiceName;
use accipiter_storage::places::PlaceDeclaration;
use accipiter_storage::secrets::SecretReference;
use toml::{Table, Value};

use super::form::{development_mode, table_at};
use super::merged::Found;
use super::problem::Problem;
use super::schema::SECRET_PREFIX;

/// The most time-stamp services (AUD-7.5).
const MAX_SERVICES: usize = 2;

/// The dotted name of the array of time-stamp services.
const TIMESTAMPS: &str = "audit.timestamps";

/// One entry of `[[audit.timestamps]]` (AUD-7.5).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TimestampServiceSettings {
    /// `name`.
    pub name: ServiceName,
    /// `url`: where requests are sent (RFC 3161, section 3.4).
    pub url: String,
    /// `certificate`: the secret of the PEM certificate that signs its time stamps.
    pub certificate: SecretReference,
}

/// Every problem of `[storage.seals_copy]` and of `[[audit.timestamps]]`.
pub fn findings(table: &Table, found: &mut Vec<Found>) {
    if let Some(section) =
        table_at(table, "storage").and_then(|storage| table_at(storage, "seals_copy"))
    {
        super::startup::place_findings("seals_copy", Some(section), found);
    }
    read_timestamps(table, found);
}

/// `[storage.seals_copy]`, when declared and valid.
pub fn seals_copy(storage: &Table) -> Option<PlaceDeclaration> {
    super::startup::place_declaration(table_at(storage, "seals_copy")?)
}

/// The entries of `[[audit.timestamps]]`, none when absent; `None` when one is a problem,
/// which [`findings`] reports.
pub fn timestamp_services(table: &Table) -> Option<Vec<TimestampServiceSettings>> {
    let mut found = Vec::new();
    let services = read_timestamps(table, &mut found);
    found.is_empty().then_some(services)
}

/// The entries of `[[audit.timestamps]]`, each problem added to `found`.
fn read_timestamps(table: &Table, found: &mut Vec<Found>) -> Vec<TimestampServiceSettings> {
    let Some(entries) = table_at(table, "audit")
        .and_then(|audit| audit.get("timestamps"))
        .and_then(Value::as_array)
    else {
        return Vec::new();
    };
    if entries.len() > MAX_SERVICES {
        found.push((TIMESTAMPS.to_owned(), Problem::ValueNotAllowed));
    }
    let development = development_mode(table);
    let mut names = BTreeSet::new();
    let mut services = Vec::new();
    for (index, entry) in entries.iter().enumerate() {
        let path = |key: &str| format!("{TIMESTAMPS}[{index}].{key}");
        let entry = entry.as_table();
        let text = |key: &str| {
            entry
                .and_then(|entry| entry.get(key))
                .and_then(Value::as_str)
        };
        let name = text("name").and_then(ServiceName::new);
        let unique = name.as_ref().is_some_and(|name| names.insert(name.clone()));
        if !unique {
            found.push((path("name"), missing_or_not_allowed(text("name"))));
        }
        let url = text("url").filter(|url| url_allowed(url, development));
        if url.is_none() {
            found.push((path("url"), missing_or_not_allowed(text("url"))));
        }
        let certificate = text("certificate")
            .and_then(|reference| reference.strip_prefix(SECRET_PREFIX))
            .and_then(SecretReference::named);
        if certificate.is_none() {
            found.push((
                path("certificate"),
                missing_or_not_allowed(text("certificate")),
            ));
        }
        if let (Some(name), Some(url), Some(certificate), true) = (name, url, certificate, unique) {
            services.push(TimestampServiceSettings {
                name,
                url: url.to_owned(),
                certificate,
            });
        }
    }
    services
}

/// `required` when the key is absent, else `value not allowed`.
fn missing_or_not_allowed(value: Option<&str>) -> Problem {
    if value.is_none() {
        Problem::Required
    } else {
        Problem::ValueNotAllowed
    }
}

/// Whether `url` is an `https://` address, or an `http://` one in development mode (AUD-7.5).
fn url_allowed(url: &str, development: bool) -> bool {
    let after = |scheme: &str| {
        url.strip_prefix(scheme)
            .is_some_and(|rest| !rest.is_empty())
    };
    after("https://") || (development && after("http://"))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read(text: &str) -> (Vec<TimestampServiceSettings>, Vec<Found>) {
        let table: Table = text.parse().unwrap();
        let mut found = Vec::new();
        (read_timestamps(&table, &mut found), found)
    }

    const ENTRY: &str = "[[audit.timestamps]]\nname = \"tsa-a\"\nurl = \"https://tsa-a.test.example/tsr\"\ncertificate = \"secret:tsa_a\"\n";

    /// A `file:///<absolute path>` URL on this platform (OPS-2.8): Windows paths start with a drive.
    fn local_url(path: &str) -> String {
        if cfg!(windows) {
            format!("file:///C:{path}")
        } else {
            format!("file://{path}")
        }
    }

    #[test]
    fn ops_2_12_the_copy_is_a_place_with_its_own_credentials_only_on_object_storage() {
        let findings = |text: &str| {
            let mut found = Vec::new();
            findings(&text.parse().unwrap(), &mut found);
            found
        };
        let copy_url = format!("url = \"{}\"\n", local_url("/mnt/backup/seals"));
        let local = format!("[storage.seals_copy]\n{copy_url}max_bytes = \"20GB\"\n");
        assert_eq!(findings(&local), []);
        let table: Table = local.parse().unwrap();
        let copy = seals_copy(table_at(&table, "storage").unwrap()).unwrap();
        assert!(matches!(
            copy.location,
            accipiter_storage::places::PlaceLocation::Local { .. }
        ));
        assert_eq!(
            findings("[storage.seals_copy]\nurl = \"s3://copy\"\nmax_bytes = \"20GB\"\n"),
            [(
                "storage.seals_copy.credentials".to_owned(),
                Problem::Required
            )]
        );
        assert_eq!(
            findings(&format!("{local}credentials = \"secret:copy\"\n")),
            [(
                "storage.seals_copy.credentials".to_owned(),
                Problem::ValueNotAllowed
            )]
        );
        assert_eq!(
            findings(&format!("[storage.seals_copy]\n{copy_url}")),
            [("storage.seals_copy.max_bytes".to_owned(), Problem::Required)]
        );
        assert_eq!(findings(""), []);
    }

    #[test]
    fn aud_7_5_two_services_are_read() {
        let text = format!(
            "{ENTRY}[[audit.timestamps]]\nname = \"tsa-b\"\nurl = \"https://tsa-b.test.example\"\ncertificate = \"secret:tsa_b\"\n"
        );
        let (services, found) = read(&text);
        assert_eq!(found, []);
        assert_eq!(services.len(), 2);
        assert_eq!(services[0].name.as_str(), "tsa-a");
        assert_eq!(services[1].certificate.as_str(), "tsa_b");
        assert_eq!(read("").0, []);
    }

    #[test]
    fn aud_7_5_more_than_two_a_bad_or_shared_name_or_a_plain_url_are_not_allowed() {
        let (_, found) = read(&ENTRY.repeat(3));
        assert!(found.contains(&(TIMESTAMPS.to_owned(), Problem::ValueNotAllowed)));
        assert!(found.contains(&(
            "audit.timestamps[1].name".to_owned(),
            Problem::ValueNotAllowed
        )));
        let (_, found) =
            read("[[audit.timestamps]]\nname = \"TSA.A\"\nurl = \"http://tsa.test.example\"\n");
        assert_eq!(
            found,
            [
                (
                    "audit.timestamps[0].name".to_owned(),
                    Problem::ValueNotAllowed
                ),
                (
                    "audit.timestamps[0].url".to_owned(),
                    Problem::ValueNotAllowed
                ),
                (
                    "audit.timestamps[0].certificate".to_owned(),
                    Problem::Required
                ),
            ]
        );
        let (services, found) = read(&format!(
            "[identity]\ndev_issuer = true\n{}",
            ENTRY.replace("https://", "http://")
        ));
        assert_eq!((services.len(), found), (1, Vec::new()));
    }
}
