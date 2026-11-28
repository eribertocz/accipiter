//! Reading the command line of `accipiter` (ADM-2.10, ADM-2.12, ADM-2.13).
//!
//! The arguments are read with the standard library only. An argument that is not understood is
//! never kept, so it can never be printed (ADM-2.13).

use std::ffi::OsString;
use std::path::PathBuf;

/// A command the command line understood.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Command {
    /// `accipiter check`, with the configuration files in the order given (ADM-2.4).
    Check(Vec<PathBuf>),
    /// A command or option this version does not offer yet (ADM-2.12).
    NotYetAvailable(LaterCommand),
}

/// The commands and options that arrive in a later version (ADM-2.12).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LaterCommand {
    /// `accipiter serve`.
    Serve,
    /// `accipiter identity explain`.
    IdentityExplain,
    /// `accipiter check --connect`.
    CheckConnect,
    /// `accipiter admin`.
    Admin,
    /// `accipiter audit verify`.
    AuditVerify,
    /// `accipiter receipt verify`.
    ReceiptVerify,
}

impl LaterCommand {
    /// The command as the line `ACC_NOT_YET_AVAILABLE` names it.
    pub fn name(self) -> &'static str {
        match self {
            Self::Serve => "serve",
            Self::IdentityExplain => "identity explain",
            Self::CheckConnect => "check --connect",
            Self::Admin => "admin",
            Self::AuditVerify => "audit verify",
            Self::ReceiptVerify => "receipt verify",
        }
    }

    /// The version in which the command arrives.
    pub fn version(self) -> &'static str {
        match self {
            Self::Serve | Self::IdentityExplain => "0.2.0",
            Self::CheckConnect | Self::Admin => "0.3.0",
            Self::AuditVerify => "0.5.0",
            Self::ReceiptVerify => "0.6.0",
        }
    }
}

/// The command that was being read when an argument was not understood (ADM-2.13).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UsageError {
    /// The top level: no command, or an unknown one.
    Accipiter,
    /// An option of `check`.
    Check,
    /// The subcommand of `identity`.
    Identity,
    /// The subcommand of `audit`.
    Audit,
    /// The subcommand of `receipt`.
    Receipt,
}

impl UsageError {
    /// The command as the line `ACC_ADM_USAGE_INVALID` names it.
    pub fn command(self) -> &'static str {
        match self {
            Self::Accipiter => "accipiter",
            Self::Check => "check",
            Self::Identity => "identity",
            Self::Audit => "audit",
            Self::Receipt => "receipt",
        }
    }
}

/// Read the arguments that follow the program name.
pub fn parse(arguments: impl IntoIterator<Item = OsString>) -> Result<Command, UsageError> {
    let mut arguments = arguments.into_iter();
    let Some(command) = arguments.next() else {
        return Err(UsageError::Accipiter);
    };
    match command.to_str() {
        Some("check") => parse_check(arguments),
        Some("serve") => Ok(Command::NotYetAvailable(LaterCommand::Serve)),
        Some("admin") => Ok(Command::NotYetAvailable(LaterCommand::Admin)),
        Some("identity") => subcommand(
            arguments,
            "explain",
            LaterCommand::IdentityExplain,
            UsageError::Identity,
        ),
        Some("audit") => subcommand(
            arguments,
            "verify",
            LaterCommand::AuditVerify,
            UsageError::Audit,
        ),
        Some("receipt") => subcommand(
            arguments,
            "verify",
            LaterCommand::ReceiptVerify,
            UsageError::Receipt,
        ),
        _ => Err(UsageError::Accipiter),
    }
}

fn subcommand(
    mut arguments: impl Iterator<Item = OsString>,
    expected: &str,
    later: LaterCommand,
    error: UsageError,
) -> Result<Command, UsageError> {
    match arguments.next() {
        Some(name) if name.to_str() == Some(expected) => Ok(Command::NotYetAvailable(later)),
        _ => Err(error),
    }
}

fn parse_check(mut arguments: impl Iterator<Item = OsString>) -> Result<Command, UsageError> {
    let mut files = Vec::new();
    let mut connect = false;
    while let Some(argument) = arguments.next() {
        match argument.to_str() {
            Some("--config") => {
                files.push(PathBuf::from(arguments.next().ok_or(UsageError::Check)?));
            }
            Some("--connect") => connect = true,
            _ => return Err(UsageError::Check),
        }
    }
    if connect {
        return Ok(Command::NotYetAvailable(LaterCommand::CheckConnect));
    }
    Ok(Command::Check(files))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse_text(arguments: &[&str]) -> Result<Command, UsageError> {
        parse(arguments.iter().map(OsString::from))
    }

    #[test]
    fn adm_2_10_config_may_be_repeated_and_keeps_its_order() {
        let command = parse_text(&["check", "--config", "b.toml", "--config", "a.toml"]);
        assert_eq!(
            command,
            Ok(Command::Check(vec![
                PathBuf::from("b.toml"),
                PathBuf::from("a.toml")
            ]))
        );
    }

    #[test]
    fn adm_2_12_connect_is_not_yet_available() {
        let command = parse_text(&["check", "--connect", "--config", "a.toml"]);
        assert_eq!(
            command,
            Ok(Command::NotYetAvailable(LaterCommand::CheckConnect))
        );
    }

    #[test]
    fn adm_2_13_usage_errors_name_the_command_being_read() {
        assert_eq!(parse_text(&[]), Err(UsageError::Accipiter));
        assert_eq!(parse_text(&["chek"]), Err(UsageError::Accipiter));
        assert_eq!(parse_text(&["check", "--config"]), Err(UsageError::Check));
        assert_eq!(
            parse_text(&["check", "--connect", "--other"]),
            Err(UsageError::Check)
        );
        assert_eq!(
            parse_text(&["identity", "explains"]),
            Err(UsageError::Identity)
        );
        assert_eq!(parse_text(&["audit"]), Err(UsageError::Audit));
        assert_eq!(parse_text(&["receipt", "check"]), Err(UsageError::Receipt));
    }
}
