//! The problems a configuration report names, one per message of ADM-2.11.

use super::schema::ValueKind;

/// One problem of a configuration, with its fixed message and the rule it breaks (ADM-2.11).
///
/// A problem holds no value of the configuration (ERR-1.5).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Problem {
    /// No `--config` was given (ADM-2.10).
    NoConfigurationFile,
    /// The file given cannot be read (ADM-2.10).
    CannotBeRead,
    /// The file is not valid TOML (ADM-2.3).
    NotValidToml,
    /// The key is not one the reference shows (ADM-2.3).
    UnknownKey,
    /// The value does not have the TOML type the reference shows (ADM-2.9).
    WrongType(ValueKind),
    /// The reference shows a secret reference and the value is not one (ADM-2.2).
    SecretReferenceRequired,
    /// The value is a secret reference and the reference shows none (ADM-2.2).
    SecretReferenceNotAllowed,
    /// The key is defined in an earlier file too (ADM-2.10).
    DefinedInMoreThanOneFile,
}

impl Problem {
    /// The fixed message of the problem.
    pub fn message(self) -> String {
        match self {
            Self::NoConfigurationFile => "no configuration file".to_owned(),
            Self::CannotBeRead => "cannot be read".to_owned(),
            Self::NotValidToml => "not valid TOML".to_owned(),
            Self::UnknownKey => "unknown key".to_owned(),
            Self::WrongType(kind) => format!("wrong type, expected {}", kind.name()),
            Self::SecretReferenceRequired => "secret reference required".to_owned(),
            Self::SecretReferenceNotAllowed => "secret reference not allowed".to_owned(),
            Self::DefinedInMoreThanOneFile => "defined in more than one file".to_owned(),
        }
    }

    /// The identifier of the rule the problem breaks.
    pub fn rule(self) -> &'static str {
        match self {
            Self::NoConfigurationFile | Self::CannotBeRead | Self::DefinedInMoreThanOneFile => {
                "ADM-2.10"
            }
            Self::NotValidToml | Self::UnknownKey => "ADM-2.3",
            Self::WrongType(_) => "ADM-2.9",
            Self::SecretReferenceRequired | Self::SecretReferenceNotAllowed => "ADM-2.2",
        }
    }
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
            (Problem::UnknownKey, "unknown key", "ADM-2.3"),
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
        ];
        for (problem, message, rule) in expected {
            assert_eq!(problem.message(), message);
            assert_eq!(problem.rule(), rule);
        }
    }
}
