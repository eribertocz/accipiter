//! Reading `accipiter admin` (ADM-1.4): `admin --server <address> --token-file <file> models
//! <list | register <file> [--label <text>] | propose <version> | approve <version> |
//! activate <version>>`.
//!
//! The token is never an argument: only the path of the file that holds it is (ADM-1.4).

use std::ffi::OsString;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};
use std::path::PathBuf;

use super::{Command, UsageError};

/// The server `accipiter admin` calls: an `https://` address, or an `http://` one to a loopback
/// address or to `localhost`, the address of plain HTTP on one computer (ADM-1.4, API-2.2a). The
/// client connects to `localhost` only at a loopback address.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ServerAddress(String);

impl ServerAddress {
    /// The address `text`, or `None` when it is neither an `https://` address nor an `http://`
    /// address whose host is a loopback IP address or `localhost`.
    pub fn new(text: &str) -> Option<Self> {
        if let Some(rest) = text.strip_prefix("https://") {
            return (!authority(rest).is_empty()).then(|| Self(text.to_owned()));
        }
        let rest = text.strip_prefix("http://")?;
        let host = host(authority(rest))?;
        (host == LOCALHOST || host_address(host).is_some_and(|address| address.is_loopback()))
            .then(|| Self(text.to_owned()))
    }

    /// The address with the path `path` appended, without a doubled slash.
    pub fn join(&self, path: &str) -> String {
        format!("{}{path}", self.0.trim_end_matches('/'))
    }
}

/// The host name of plain HTTP on one computer (API-2.2a).
const LOCALHOST: &str = "localhost";

/// The authority of an address after its scheme: up to the first `/`, `?` or `#`.
fn authority(rest: &str) -> &str {
    rest.split(['/', '?', '#']).next().unwrap_or_default()
}

/// The host of an authority, `[v6]:port`, `host:port` or without a port; `None` with user
/// information or with a port that is not one.
fn host(authority: &str) -> Option<&str> {
    if authority.contains('@') {
        return None;
    }
    let end = match authority.find(']') {
        Some(bracket) => bracket + 1,
        None => authority.find(':').unwrap_or(authority.len()),
    };
    let (host, after) = authority.split_at(end);
    (after.is_empty() || after.strip_prefix(':').is_some_and(is_port)).then_some(host)
}

/// The IP address `host` is: an IPv6 one in brackets or an IPv4 one; `None` for a name.
fn host_address(host: &str) -> Option<IpAddr> {
    match host.strip_prefix('[') {
        Some(rest) => rest
            .strip_suffix(']')?
            .parse::<Ipv6Addr>()
            .ok()
            .map(IpAddr::V6),
        None => host.parse::<Ipv4Addr>().ok().map(IpAddr::V4),
    }
}

fn is_port(text: &str) -> bool {
    !text.is_empty() && text.parse::<u16>().is_ok()
}

/// What `accipiter admin models` asks (ADM-1.4, ADM-3).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ModelCommand {
    /// `models list`.
    List,
    /// `models register <file> [--label <text>]`.
    Register {
        /// The local file of the model, whose content is sent (ADM-3.1).
        file: PathBuf,
        /// The informative label.
        label: Option<String>,
    },
    /// `models propose <version>`.
    Propose(String),
    /// `models approve <version>`.
    Approve(String),
    /// `models activate <version>`.
    Activate(String),
}

/// `accipiter admin`, as the command line gave it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AdminCommand {
    /// The server.
    pub server: ServerAddress,
    /// The file that holds the access token.
    pub token_file: PathBuf,
    /// What is asked of the model registry.
    pub models: ModelCommand,
}

/// Reads the arguments after `admin`.
pub fn parse_admin(mut arguments: impl Iterator<Item = OsString>) -> Result<Command, UsageError> {
    let usage = || UsageError::Admin;
    let mut server = None;
    let mut token_file = None;
    loop {
        let argument = arguments.next().ok_or_else(usage)?;
        match argument.to_str() {
            Some("--server") if server.is_none() => {
                let text = arguments.next().ok_or_else(usage)?;
                server = Some(
                    text.to_str()
                        .and_then(ServerAddress::new)
                        .ok_or_else(usage)?,
                );
            }
            Some("--token-file") if token_file.is_none() => {
                token_file = Some(PathBuf::from(arguments.next().ok_or_else(usage)?));
            }
            Some("models") => break,
            _ => return Err(UsageError::Admin),
        }
    }
    let models = parse_models(arguments)?;
    Ok(Command::Admin(AdminCommand {
        server: server.ok_or_else(usage)?,
        token_file: token_file.ok_or_else(usage)?,
        models,
    }))
}

/// Reads the subcommand of `models` and its arguments.
fn parse_models(mut arguments: impl Iterator<Item = OsString>) -> Result<ModelCommand, UsageError> {
    let usage = || UsageError::Admin;
    let subcommand = arguments.next().ok_or_else(usage)?;
    let mut text = || -> Result<String, UsageError> {
        arguments
            .next()
            .and_then(|argument| argument.into_string().ok())
            .ok_or_else(usage)
    };
    let command = match subcommand.to_str() {
        Some("list") => ModelCommand::List,
        Some("propose") => ModelCommand::Propose(text()?),
        Some("approve") => ModelCommand::Approve(text()?),
        Some("activate") => ModelCommand::Activate(text()?),
        Some("register") => {
            let file = PathBuf::from(text()?);
            let label = match text() {
                Err(_) => None,
                Ok(option) if option == "--label" => Some(text()?),
                Ok(_) => return Err(UsageError::Admin),
            };
            ModelCommand::Register { file, label }
        }
        _ => return Err(UsageError::Admin),
    };
    match text() {
        Err(_) => Ok(command),
        Ok(_) => Err(UsageError::Admin),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse_text(arguments: &[&str]) -> Result<Command, UsageError> {
        parse_admin(arguments.iter().map(OsString::from))
    }

    fn admin(server: &str, models: ModelCommand) -> Command {
        Command::Admin(AdminCommand {
            server: ServerAddress::new(server).unwrap(),
            token_file: PathBuf::from("t"),
            models,
        })
    }

    /// The words of `line`, separated by spaces.
    fn words(line: &str) -> Vec<&str> {
        line.split_whitespace().collect()
    }

    #[test]
    fn adm_1_4_the_syntax_of_admin_models() {
        let server = "https://a.test.example";
        let with = |rest: &str| {
            parse_text(&words(&format!(
                "--server {server} --token-file t models {rest}"
            )))
        };
        assert_eq!(with("list"), Ok(admin(server, ModelCommand::List)));
        let register = |label: Option<&str>| {
            admin(
                server,
                ModelCommand::Register {
                    file: PathBuf::from("m.yaml"),
                    label: label.map(str::to_owned),
                },
            )
        };
        assert_eq!(with("register m.yaml --label r4"), Ok(register(Some("r4"))));
        assert_eq!(with("register m.yaml"), Ok(register(None)));
        assert_eq!(
            with("activate abc"),
            Ok(admin(server, ModelCommand::Activate("abc".to_owned())))
        );
        let reversed = words("--token-file t --server https://a.test.example models approve abc");
        assert_eq!(
            parse_text(&reversed),
            Ok(admin(server, ModelCommand::Approve("abc".to_owned())))
        );
    }

    #[test]
    fn adm_2_13_admin_usage_errors_name_admin() {
        let options = "--server https://a.test.example --token-file t";
        let lines = [
            String::new(),
            "models list".to_owned(),
            "--server https://a.test.example models list".to_owned(),
            "--token-file t models list".to_owned(),
            options.to_owned(),
            format!("{options} models"),
            format!("{options} models rollback"),
            format!("{options} models propose"),
            format!("{options} models list x"),
            format!("{options} models register f --tag x"),
            format!("{options} models register f --label"),
            "--token secret models list".to_owned(),
            "--server http://a.test.example --token-file t models list".to_owned(),
        ];
        for line in lines {
            assert_eq!(parse_text(&words(&line)), Err(UsageError::Admin), "{line}");
        }
    }

    #[test]
    fn adm_1_4_plain_http_only_to_a_loopback_address() {
        for accepted in [
            "https://a.test.example",
            "https://a.test.example:8443/base",
            "http://127.0.0.1:8080",
            "http://127.0.0.1",
            "http://[::1]:8080",
            "http://localhost:8080",
            "http://localhost",
        ] {
            assert!(ServerAddress::new(accepted).is_some(), "{accepted}");
        }
        for refused in [
            "http://a.test.example",
            "http://192.0.2.1:8080",
            "http://127.0.0.1.test.example",
            "http://user@127.0.0.1",
            "http://127.0.0.1:port",
            "http://localhost:port",
            "http://localhost.test.example",
            "http://user@localhost",
            "http://[::1",
            "http://[::1]8080",
            "http://[192.0.2.1]:8080",
            "http://a]localhost",
            "ftp://127.0.0.1",
            "https://",
            "127.0.0.1:8080",
        ] {
            assert!(ServerAddress::new(refused).is_none(), "{refused}");
        }
        let server = ServerAddress::new("https://a.test.example/").unwrap();
        assert_eq!(
            server.join("/v1/admin/models"),
            "https://a.test.example/v1/admin/models"
        );
    }
}
