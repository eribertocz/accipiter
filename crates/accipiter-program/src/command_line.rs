//! Reading the command line of `accipiter` (ADM-1.4, ADM-2.4a, ADM-2.10, ADM-2.12, ADM-2.13,
//! RCP-6.3a).
//!
//! The arguments are read with the standard library only. An argument that is not understood is
//! never kept, so it can never be printed (ADM-2.13).

pub mod admin;

use std::ffi::OsString;
use std::path::PathBuf;

use accipiter_core::{AuditRange, parse_instant};

pub use admin::{AdminCommand, ModelCommand};

/// A command the command line understood.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Command {
    /// `accipiter check`, with the configuration files in the order given (ADM-2.4).
    Check(Vec<PathBuf>),
    /// `accipiter check --connect`, with the configuration files in the order given (ADM-2.4a).
    CheckConnect(Vec<PathBuf>),
    /// `accipiter admin` (ADM-1.4).
    Admin(AdminCommand),
    /// `accipiter serve`, with the configuration files in the order given (ADM-2.12).
    Serve(Vec<PathBuf>),
    /// `accipiter identity explain` (IDN-13.1).
    Explain {
        /// The configuration files, in the order given.
        files: Vec<PathBuf>,
        /// The file that holds the token.
        token_file: PathBuf,
    },
    /// `accipiter audit verify` (AUD-8.4a).
    AuditVerify {
        /// The configuration of the installation, read for its places and secrets directory.
        config: PathBuf,
        /// The JSON Web Key Set of the public seal keys the operator trusts.
        keys: PathBuf,
        /// The range of `--from` and `--to`.
        range: AuditRange,
    },
    /// `accipiter --version` (ADM-10.1).
    Version,
    /// `accipiter probe`, with the configuration files in the order given (ADM-10.2).
    Probe(Vec<PathBuf>),
    /// `accipiter backup verify` (ADM-10.9).
    BackupVerify {
        /// The configuration of the installation, read for its seal signing key only.
        config: PathBuf,
        /// The directory that holds the copies `durable/` and `seals/`.
        source: PathBuf,
        /// The JSON Web Key Set of other public seal keys the operator trusts.
        keys: Option<PathBuf>,
    },
    /// `accipiter receipt verify` (RCP-6.3a).
    ReceiptVerify(ReceiptFiles),
}

/// The local files `receipt verify` reads (RCP-6.3a).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ReceiptFiles {
    /// `--receipt`: the compact JWS of a receipt; absent when it is the one inside the file of
    /// the result (RCP-7.4).
    pub receipt: Option<PathBuf>,
    /// `--keys`: a JWKS document of the receipt keys.
    pub keys: PathBuf,
    /// `--result`: the result, as the API door delivered it, if given.
    pub result: Option<PathBuf>,
}

/// The command that was being read when an argument was not understood (ADM-2.13).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UsageError {
    /// The top level: no command, or an unknown one.
    Accipiter,
    /// An option of `check`.
    Check,
    /// An option of `serve`.
    Serve,
    /// An option of `identity explain`, or its missing `--token-file` (IDN-13.4).
    IdentityExplain,
    /// The subcommand of `identity`.
    Identity,
    /// The subcommand of `audit`.
    Audit,
    /// An option of `audit verify`, missing, repeated or invalid (AUD-8.4a).
    AuditVerify,
    /// The subcommand of `receipt`.
    Receipt,
    /// An option of `receipt verify`, missing or repeated (RCP-6.3a).
    ReceiptVerify,
    /// An option or a subcommand of `admin` (ADM-1.4).
    Admin,
    /// An option of `probe`.
    Probe,
    /// The subcommand of `backup`.
    Backup,
    /// An option of `backup verify`, missing, repeated or invalid (ADM-10.9).
    BackupVerify,
}

impl UsageError {
    /// The command as the line `ACC_ADM_USAGE_INVALID` names it.
    pub fn command(self) -> &'static str {
        match self {
            Self::Accipiter => "accipiter",
            Self::Check => "check",
            Self::Serve => "serve",
            Self::IdentityExplain => "identity explain",
            Self::Identity => "identity",
            Self::Audit => "audit",
            Self::AuditVerify => "audit verify",
            Self::Receipt => "receipt",
            Self::ReceiptVerify => "receipt verify",
            Self::Admin => "admin",
            Self::Probe => "probe",
            Self::Backup => "backup",
            Self::BackupVerify => "backup verify",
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
        Some("serve") => files(arguments, UsageError::Serve).map(Command::Serve),
        Some("probe") => files(arguments, UsageError::Probe).map(Command::Probe),
        Some("--version") if arguments.next().is_none() => Ok(Command::Version),
        Some("admin") => admin::parse_admin(arguments),
        Some("identity") => match arguments.next() {
            Some(name) if name.to_str() == Some("explain") => parse_explain(arguments),
            _ => Err(UsageError::Identity),
        },
        Some("audit") => match arguments.next() {
            Some(name) if name.to_str() == Some("verify") => parse_audit_verify(arguments),
            _ => Err(UsageError::Audit),
        },
        Some("backup") => match arguments.next() {
            Some(name) if name.to_str() == Some("verify") => parse_backup_verify(arguments),
            _ => Err(UsageError::Backup),
        },
        Some("receipt") => match arguments.next() {
            Some(name) if name.to_str() == Some("verify") => parse_receipt_verify(arguments),
            _ => Err(UsageError::Receipt),
        },
        _ => Err(UsageError::Accipiter),
    }
}

/// Reads the options of `receipt verify`: `--keys`, required, and `--receipt` and `--result`, at
/// least one of them, each at most once (RCP-6.3a, RCP-7.4).
fn parse_receipt_verify(arguments: impl Iterator<Item = OsString>) -> Result<Command, UsageError> {
    let invalid = UsageError::ReceiptVerify;
    let names = ["--receipt", "--keys", "--result"];
    let [receipt, Some(keys), result] = once_each(arguments, names, invalid)? else {
        return Err(invalid);
    };
    if receipt.is_none() && result.is_none() {
        return Err(invalid);
    }
    Ok(Command::ReceiptVerify(ReceiptFiles {
        receipt: receipt.map(PathBuf::from),
        keys: PathBuf::from(keys),
        result: result.map(PathBuf::from),
    }))
}

/// The values of the options `names`, each given at most once and followed by its value, in the
/// order of `names`.
fn once_each<const COUNT: usize>(
    mut arguments: impl Iterator<Item = OsString>,
    names: [&str; COUNT],
    invalid: UsageError,
) -> Result<[Option<OsString>; COUNT], UsageError> {
    let mut values = [const { None }; COUNT];
    while let Some(argument) = arguments.next() {
        let found = names
            .iter()
            .zip(values.iter_mut())
            .find(|(name, _)| argument.to_str() == Some(**name));
        let (_, value) = found.ok_or(invalid)?;
        if value.replace(arguments.next().ok_or(invalid)?).is_some() {
            return Err(invalid);
        }
    }
    Ok(values)
}

/// Reads the options of `audit verify`: `--config`, `--keys`, `--from` and `--to`, each once
/// and required; `--from` and `--to` are RFC 3339 instants, `--from` before `--to` (AUD-8.4a).
fn parse_audit_verify(arguments: impl Iterator<Item = OsString>) -> Result<Command, UsageError> {
    let invalid = UsageError::AuditVerify;
    let names = ["--config", "--keys", "--from", "--to"];
    let [Some(config), Some(keys), Some(from), Some(to)] = once_each(arguments, names, invalid)?
    else {
        return Err(invalid);
    };
    let instant = |text: OsString| text.to_str().and_then(parse_instant).ok_or(invalid);
    let range = AuditRange::new(instant(from)?, instant(to)?).ok_or(invalid)?;
    Ok(Command::AuditVerify {
        config: PathBuf::from(config),
        keys: PathBuf::from(keys),
        range,
    })
}

/// Reads the options of `backup verify`: `--config` and `--source`, required, and `--keys`, each
/// once (ADM-10.9).
fn parse_backup_verify(arguments: impl Iterator<Item = OsString>) -> Result<Command, UsageError> {
    let invalid = UsageError::BackupVerify;
    let names = ["--config", "--source", "--keys"];
    let [Some(config), Some(source), keys] = once_each(arguments, names, invalid)? else {
        return Err(invalid);
    };
    Ok(Command::BackupVerify {
        config: PathBuf::from(config),
        source: PathBuf::from(source),
        keys: keys.map(PathBuf::from),
    })
}

/// Reads the `--config <path>` options of a command that has no other, in the order given.
fn files(
    mut arguments: impl Iterator<Item = OsString>,
    invalid: UsageError,
) -> Result<Vec<PathBuf>, UsageError> {
    let mut files = Vec::new();
    while let Some(argument) = arguments.next() {
        if argument.to_str() != Some("--config") {
            return Err(invalid);
        }
        files.push(PathBuf::from(arguments.next().ok_or(invalid)?));
    }
    Ok(files)
}

/// Reads the options of `identity explain`: `--config <path>`, repeated, and one
/// `--token-file <path>`, which is required.
fn parse_explain(mut arguments: impl Iterator<Item = OsString>) -> Result<Command, UsageError> {
    let mut files = Vec::new();
    let mut token_file = None;
    while let Some(argument) = arguments.next() {
        let value = || UsageError::IdentityExplain;
        match argument.to_str() {
            Some("--config") => files.push(PathBuf::from(arguments.next().ok_or_else(value)?)),
            Some("--token-file") if token_file.is_none() => {
                token_file = Some(PathBuf::from(arguments.next().ok_or_else(value)?));
            }
            _ => return Err(UsageError::IdentityExplain),
        }
    }
    let token_file = token_file.ok_or(UsageError::IdentityExplain)?;
    Ok(Command::Explain { files, token_file })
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
        return Ok(Command::CheckConnect(files));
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
    fn adm_2_4a_check_connect_reads_its_configuration_files() {
        let command = parse_text(&["check", "--connect", "--config", "a.toml"]);
        assert_eq!(
            command,
            Ok(Command::CheckConnect(vec![PathBuf::from("a.toml")]))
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
        assert_eq!(parse_text(&["serve", "--port"]), Err(UsageError::Serve));
        assert_eq!(parse_text(&["serve", "--config"]), Err(UsageError::Serve));
    }

    #[test]
    fn idn_13_4_explain_requires_a_token_file_and_names_itself_in_usage_errors() {
        let explain = ["identity", "explain", "--config", "a.toml"];
        assert_eq!(parse_text(&explain), Err(UsageError::IdentityExplain));
        let twice = [
            "identity",
            "explain",
            "--token-file",
            "t",
            "--token-file",
            "u",
        ];
        assert_eq!(parse_text(&twice), Err(UsageError::IdentityExplain));
        assert_eq!(UsageError::IdentityExplain.command(), "identity explain");
        let command = parse_text(&["identity", "explain", "--token-file", "t", "--config", "a"]);
        assert_eq!(
            command,
            Ok(Command::Explain {
                files: vec![PathBuf::from("a")],
                token_file: PathBuf::from("t"),
            })
        );
    }

    #[test]
    fn aud_8_4a_audit_verify_reads_its_four_options_once_each() {
        let complete = [
            "audit",
            "verify",
            "--config",
            "a.toml",
            "--keys",
            "keys.json",
            "--from",
            "2026-11-28T00:00:00Z",
            "--to",
            "2026-11-29T00:00:00Z",
        ];
        let Ok(Command::AuditVerify { config, keys, .. }) = parse_text(&complete) else {
            panic!("audit verify");
        };
        assert_eq!(
            (config, keys),
            (PathBuf::from("a.toml"), PathBuf::from("keys.json"))
        );
        let invalid = Err(UsageError::AuditVerify);
        assert_eq!(parse_text(&complete[..8]), invalid);
        let mut repeated = complete.to_vec();
        repeated.extend(["--keys", "other.json"]);
        assert_eq!(parse_text(&repeated), invalid);
        let mut inverted = complete;
        inverted.swap(7, 9);
        assert_eq!(parse_text(&inverted), invalid);
        let mut unknown = complete.to_vec();
        unknown.push("--force");
        assert_eq!(parse_text(&unknown), invalid);
        assert_eq!(UsageError::AuditVerify.command(), "audit verify");
    }

    #[test]
    fn rcp_7_4_receipt_verify_reads_the_keys_and_a_receipt_or_a_result() {
        let files = |receipt: Option<&str>, result: Option<&str>| {
            Ok(Command::ReceiptVerify(ReceiptFiles {
                receipt: receipt.map(PathBuf::from),
                keys: PathBuf::from("keys.json"),
                result: result.map(PathBuf::from),
            }))
        };
        let short = [
            "receipt",
            "verify",
            "--keys",
            "keys.json",
            "--receipt",
            "r.jws",
        ];
        assert_eq!(parse_text(&short), files(Some("r.jws"), None));
        let mut long = short.to_vec();
        long.extend(["--result", "result.arrows"]);
        assert_eq!(
            parse_text(&long),
            files(Some("r.jws"), Some("result.arrows"))
        );
        let invalid = Err(UsageError::ReceiptVerify);
        assert_eq!(parse_text(&short[..4]), invalid);
        let mut exported = short[..4].to_vec();
        exported.extend(["--result", "result.parquet"]);
        assert_eq!(parse_text(&exported), files(None, Some("result.parquet")));
        let mut repeated = long.clone();
        repeated.extend(["--result", "other"]);
        assert_eq!(parse_text(&repeated), invalid);
        assert_eq!(parse_text(&["receipt", "verify", "--receipt"]), invalid);
        let mut unknown = long;
        unknown.push("--offline");
        assert_eq!(parse_text(&unknown), invalid);
        assert_eq!(UsageError::ReceiptVerify.command(), "receipt verify");
    }

    #[test]
    fn adm_2_12_serve_reads_its_configuration_files() {
        let command = parse_text(&["serve", "--config", "a.toml", "--config", "b.toml"]);
        assert_eq!(
            command,
            Ok(Command::Serve(vec![
                PathBuf::from("a.toml"),
                PathBuf::from("b.toml")
            ]))
        );
    }
}
