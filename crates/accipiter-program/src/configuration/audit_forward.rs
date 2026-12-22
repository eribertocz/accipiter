//! `[audit.forward]`: where the audit log is forwarded, with which authorization and in batches
//! of how many records (AUD-8.6 to AUD-8.8).
//!
//! The section is optional. When present, `otlp_endpoint` is required: an HTTPS address, or an
//! HTTP one in development mode (AUD-8.7). `authorization` is an optional secret reference, read
//! from the secrets directory at start-up like the other secrets (OPS-4.1a). `batch_max_records`
//! is an integer of at least 1, 512 when absent (AUD-8.8).

use std::num::NonZeroUsize;

use accipiter_audit::ForwardSettings;
use accipiter_storage::secrets::SecretReference;
use toml::{Table, Value};

use super::form::{development_mode, table_at};
use super::limits::count;
use super::merged::Found;
use super::problem::Problem;
use super::schema::SECRET_PREFIX;
use crate::telemetry::{EndpointProblem, OtlpEndpoint};

/// The dotted name of the section.
const SECTION: &str = "audit.forward";

/// What `[audit.forward]` declares.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AuditForwardSettings {
    /// `otlp_endpoint`: the receiver, distinct from `telemetry.otlp_endpoint` (AUD-8.7).
    pub endpoint: OtlpEndpoint,
    /// `authorization`: the secret whose value is sent as the `Authorization` header.
    pub authorization: Option<SecretReference>,
    /// `batch_max_records`.
    pub settings: ForwardSettings,
}

/// `[audit.forward]`, or `None` when it is absent or one of its keys is a problem, which
/// [`findings`] reports.
pub fn audit_forward(table: &Table) -> Option<AuditForwardSettings> {
    read(table, &mut Vec::new())
}

/// Every problem of a key of `[audit.forward]`.
pub fn findings(table: &Table, found: &mut Vec<Found>) {
    read(table, found);
}

/// `[audit.forward]`, or `None` when it is absent or one of its keys is a problem, which is
/// added to `found`.
fn read(table: &Table, found: &mut Vec<Found>) -> Option<AuditForwardSettings> {
    let section = table_at(table, "audit").and_then(|audit| table_at(audit, "forward"))?;
    let before = found.len();
    let endpoint = endpoint(section, development_mode(table), found);
    let authorization = authorization(section, found);
    let settings = settings(section, found);
    if found.len() > before {
        return None;
    }
    Some(AuditForwardSettings {
        endpoint: endpoint?,
        authorization,
        settings: settings?,
    })
}

fn endpoint(section: &Table, development: bool, found: &mut Vec<Found>) -> Option<OtlpEndpoint> {
    let key = format!("{SECTION}.otlp_endpoint");
    let Some(address) = section.get("otlp_endpoint").and_then(Value::as_str) else {
        found.push((key, Problem::Required));
        return None;
    };
    OtlpEndpoint::new(address, development)
        .map_err(|problem| {
            let problem = match problem {
                EndpointProblem::HttpsRequired => Problem::AuditForwardHttpsRequired,
                EndpointProblem::NotAnAddress => Problem::ValueNotAllowed,
            };
            found.push((key, problem));
        })
        .ok()
}

/// The secret of `authorization`, if the key is present and names one.
fn authorization(section: &Table, found: &mut Vec<Found>) -> Option<SecretReference> {
    let value = section.get("authorization")?;
    let name = value
        .as_str()
        .and_then(|reference| reference.strip_prefix(SECRET_PREFIX))
        .and_then(SecretReference::named);
    if name.is_none() {
        found.push((format!("{SECTION}.authorization"), Problem::ValueNotAllowed));
    }
    name
}

fn settings(section: &Table, found: &mut Vec<Found>) -> Option<ForwardSettings> {
    let Some(value) = section.get("batch_max_records") else {
        return Some(ForwardSettings::default());
    };
    let records = count(value)
        .and_then(|records| usize::try_from(records.get()).ok())
        .and_then(NonZeroUsize::new);
    if records.is_none() {
        found.push((
            format!("{SECTION}.batch_max_records"),
            Problem::ValueNotAllowed,
        ));
    }
    records.map(ForwardSettings::new)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parsed(text: &str) -> (Option<AuditForwardSettings>, Vec<Found>) {
        let table: Table = text.parse().unwrap();
        let mut found = Vec::new();
        (super::read(&table, &mut found), found)
    }

    #[test]
    fn aud_8_6_without_the_section_nothing_is_forwarded() {
        assert_eq!(parsed("[audit]\nretention_days = 30\n"), (None, Vec::new()));
    }

    #[test]
    fn aud_8_7_the_section_reads_its_endpoint_secret_and_batch() {
        let (settings, found) = parsed(
            "[audit.forward]\notlp_endpoint = \"https://siem.test.example:4318\"\n\
             authorization = \"secret:siem_authorization\"\nbatch_max_records = 64\n",
        );
        assert_eq!(found, Vec::new());
        let settings = settings.unwrap();
        assert_eq!(
            settings.endpoint.signal("/v1/logs"),
            "https://siem.test.example:4318/v1/logs"
        );
        assert_eq!(
            settings.authorization.unwrap().as_str(),
            "siem_authorization"
        );
        assert_eq!(settings.settings.batch_max_records().get(), 64);
    }

    #[test]
    fn aud_8_8_a_batch_holds_512_records_when_not_set() {
        let (settings, _) =
            parsed("[audit.forward]\notlp_endpoint = \"https://siem.test.example\"\n");
        let settings = settings.unwrap();
        assert_eq!(settings.settings, ForwardSettings::default());
        assert_eq!(settings.authorization, None);
    }

    #[test]
    fn aud_8_7_http_only_in_development_mode_and_every_problem_is_reported() {
        let (settings, found) = parsed(
            "[audit.forward]\notlp_endpoint = \"http://127.0.0.1:4318\"\nbatch_max_records = 0\n",
        );
        assert_eq!(settings, None);
        assert_eq!(
            found,
            [
                (
                    "audit.forward.otlp_endpoint".to_owned(),
                    Problem::AuditForwardHttpsRequired
                ),
                (
                    "audit.forward.batch_max_records".to_owned(),
                    Problem::ValueNotAllowed
                ),
            ]
        );
        let (settings, found) = parsed(
            "[identity]\ndev_issuer = true\n\
             [audit.forward]\notlp_endpoint = \"http://127.0.0.1:4318\"\n",
        );
        assert!(settings.is_some(), "{found:?}");
        let (_, found) = parsed("[audit.forward]\nbatch_max_records = 8\n");
        assert_eq!(
            found,
            [("audit.forward.otlp_endpoint".to_owned(), Problem::Required)]
        );
    }
}
