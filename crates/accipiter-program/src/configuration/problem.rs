//! The problems a configuration report names, one per message of ADM-2.11.

use accipiter_contracts::codes::StartupCode;
use accipiter_http::SettingsProblem;
use accipiter_identity::ConfigurationProblem;

use super::schema::ValueKind;

/// One problem of a configuration, with its fixed message and the rule it breaks (ADM-2.11).
///
/// A problem holds no value of the configuration (ERR-1.5).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Problem {
    /// No `--config` was given (ADM-2.10).
    NoConfigurationFile,
    /// The file given cannot be read (ADM-2.10).
    CannotBeRead,
    /// The file is not valid TOML (ADM-2.3).
    NotValidToml,
    /// The key is not one the reference shows (ADM-2.3), with those its table accepts, if any
    /// (ADM-2.11a).
    UnknownKey(Vec<String>),
    /// The value does not have the TOML type the reference shows (ADM-2.9).
    WrongType(ValueKind),
    /// The reference shows a secret reference and the value is not one (ADM-2.2).
    SecretReferenceRequired,
    /// The value is a secret reference and the reference shows none (ADM-2.2).
    SecretReferenceNotAllowed,
    /// The key is defined in an earlier file too (ADM-2.10).
    DefinedInMoreThanOneFile,
    /// A required key is missing (ADM-2.9).
    Required,
    /// A value outside its enumeration or its form (ADM-2.3, ADM-2.9).
    ValueNotAllowed,
    /// A value outside the closed list its key accepts, which goes with it (ADM-2.3, ADM-2.11a).
    ValueNotIn(Vec<&'static str>),
    /// A key whose function this build does not offer yet (ADM-2.12).
    NotYetAvailable,
    /// `doors.api.listen` is not a loopback address in development mode (IDN-12.4).
    LoopbackRequired,
    /// The door does not listen on a loopback address with plain HTTP on one computer (API-2.2a).
    PlainHttpLoopbackRequired,
    /// `[doors.api.tls]` is present with plain HTTP on one computer (API-2.2a).
    TlsWithPlainHttp,
    /// `telemetry.otlp_endpoint` is an HTTP address outside development mode (OPS-5.1).
    TelemetryHttpsRequired,
    /// `audit.forward.otlp_endpoint` is an HTTP address outside development mode (AUD-8.7).
    AuditForwardHttpsRequired,
    /// The file of a secret does not hold what its use needs, or another user may read it: the
    /// code `serve` would stop with (ADM-10.5, OPS-4.1, OPS-4.1a).
    Secret(StartupCode),
    /// `discover.value_search_fields` holds a text that is no reference of a field in any model,
    /// or one written twice (DIS-9.2a).
    ValueSearchFieldInvalid,
    /// A `[[receipts.revoked]]` entry names the key of `receipts.signing_key` (RCP-4.6b).
    RevokesSigningKey,
    /// The memory the replica declares exceeds `limits.total_memory_budget`: the code `serve`
    /// stops with (LIM-2.6).
    MemoryBudget,
    /// A constraint of the identity settings (IDN-2, IDN-12).
    Identity(ConfigurationProblem),
    /// A constraint of the settings of the API door (API-2, IDN-11.2).
    Door(SettingsProblem),
}

impl Problem {
    /// The fixed message of the problem.
    pub fn message(&self) -> String {
        match self {
            Self::NoConfigurationFile => "no configuration file".to_owned(),
            Self::CannotBeRead => "cannot be read".to_owned(),
            Self::NotValidToml => "not valid TOML".to_owned(),
            Self::UnknownKey(keys) => expected("unknown key", keys),
            Self::WrongType(kind) => format!("wrong type, expected {}", kind.name()),
            Self::SecretReferenceRequired => "secret reference required".to_owned(),
            Self::SecretReferenceNotAllowed => "secret reference not allowed".to_owned(),
            Self::DefinedInMoreThanOneFile => "defined in more than one file".to_owned(),
            Self::Required => "required".to_owned(),
            Self::ValueNotAllowed | Self::TlsWithPlainHttp => "value not allowed".to_owned(),
            Self::ValueNotIn(values) => expected("value not allowed", values),
            Self::NotYetAvailable => "not yet available".to_owned(),
            Self::LoopbackRequired => {
                "development mode listens only on the local interface".to_owned()
            }
            Self::PlainHttpLoopbackRequired => {
                "plain HTTP listens only on the local interface".to_owned()
            }
            Self::TelemetryHttpsRequired | Self::AuditForwardHttpsRequired => {
                "HTTPS required".to_owned()
            }
            Self::Secret(code) => code.text().to_owned(),
            Self::ValueSearchFieldInvalid => {
                StartupCode::DisValueSearchFieldInvalid.text().to_owned()
            }
            Self::RevokesSigningKey => "revokes the signing key".to_owned(),
            Self::MemoryBudget => StartupCode::LimMemoryBudget.text().to_owned(),
            Self::Identity(problem) => problem.message().to_owned(),
            Self::Door(problem) => problem.message().to_owned(),
        }
    }

    /// The identifier of the rule the problem breaks.
    pub fn rule(&self) -> &'static str {
        match self {
            Self::NoConfigurationFile | Self::CannotBeRead | Self::DefinedInMoreThanOneFile => {
                "ADM-2.10"
            }
            Self::NotValidToml
            | Self::UnknownKey(_)
            | Self::ValueNotAllowed
            | Self::ValueNotIn(_) => "ADM-2.3",
            Self::NotYetAvailable => "ADM-2.12",
            Self::LoopbackRequired => "IDN-12.4",
            Self::PlainHttpLoopbackRequired | Self::TlsWithPlainHttp => "API-2.2a",
            Self::TelemetryHttpsRequired => "OPS-5.1",
            Self::AuditForwardHttpsRequired => "AUD-8.7",
            Self::Secret(StartupCode::OpsSecretsPermissions) => "OPS-4.1",
            Self::Secret(_) => "OPS-4.1a",
            Self::ValueSearchFieldInvalid => "DIS-9.2a",
            Self::RevokesSigningKey => "RCP-4.6b",
            Self::MemoryBudget => "LIM-2.6",
            Self::Identity(problem) => problem.rule(),
            Self::Door(problem) => problem.rule(),
            Self::WrongType(_) | Self::Required => "ADM-2.9",
            Self::SecretReferenceRequired | Self::SecretReferenceNotAllowed => "ADM-2.2",
        }
    }
}

/// `message` and what to write instead: `accepted`, in alphabetical order (ADM-2.11a).
fn expected<T: AsRef<str>>(message: &str, accepted: &[T]) -> String {
    let mut accepted: Vec<&str> = accepted.iter().map(AsRef::as_ref).collect();
    if accepted.is_empty() {
        return message.to_owned();
    }
    accepted.sort_unstable();
    format!("{message}, expected one of: {}", accepted.join(", "))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn adm_2_11_messages_and_rules_follow_the_table() {
        let expected = [
            (
                Problem::NoConfigurationFile,
                "no configuration file",
                "ADM-2.10",
            ),
            (Problem::CannotBeRead, "cannot be read", "ADM-2.10"),
            (Problem::NotValidToml, "not valid TOML", "ADM-2.3"),
            (Problem::ValueNotAllowed, "value not allowed", "ADM-2.3"),
            (
                Problem::WrongType(ValueKind::Float),
                "wrong type, expected float",
                "ADM-2.9",
            ),
            (
                Problem::SecretReferenceRequired,
                "secret reference required",
                "ADM-2.2",
            ),
            (
                Problem::SecretReferenceNotAllowed,
                "secret reference not allowed",
                "ADM-2.2",
            ),
            (
                Problem::DefinedInMoreThanOneFile,
                "defined in more than one file",
                "ADM-2.10",
            ),
            (
                Problem::PlainHttpLoopbackRequired,
                "plain HTTP listens only on the local interface",
                "API-2.2a",
            ),
            (Problem::TlsWithPlainHttp, "value not allowed", "API-2.2a"),
            (Problem::TelemetryHttpsRequired, "HTTPS required", "OPS-5.1"),
            (
                Problem::AuditForwardHttpsRequired,
                "HTTPS required",
                "AUD-8.7",
            ),
        ];
        for (problem, message, rule) in expected {
            assert_eq!(problem.message(), message);
            assert_eq!(problem.rule(), rule);
        }
    }

    #[test]
    fn adm_2_11a_the_accepted_ones_are_said_in_alphabetical_order_when_there_are() {
        let unknown =
            |keys: &[&str]| Problem::UnknownKey(keys.iter().map(|key| (*key).to_owned()).collect());
        assert_eq!(unknown(&[]).message(), "unknown key");
        assert_eq!(
            unknown(&["b", "a"]).message(),
            "unknown key, expected one of: a, b"
        );
        let environment = Problem::ValueNotIn(vec!["production", "development", "test"]);
        assert_eq!(
            environment.message(),
            "value not allowed, expected one of: development, production, test"
        );
        assert_eq!(unknown(&["a"]).rule(), "ADM-2.3");
        assert_eq!(environment.rule(), "ADM-2.3");
    }
}
