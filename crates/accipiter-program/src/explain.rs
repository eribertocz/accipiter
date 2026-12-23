//! `accipiter identity explain`: what Accipiter would decide about a token, without a query
//! (IDN-13).
//!
//! It is a local command; no door offers it (IDN-13.2). The token is never printed nor logged
//! (IDN-13.3): the output holds only check names, codes and the identity built.

mod lines;

use std::fmt::Write as _;
use std::path::{Path, PathBuf};

use accipiter_core::{AccessToken, Clock, SystemClock, TokenValidator, UtcTimestamp};
use accipiter_identity::{
    Check, FetchedKeySource, HyperTransport, HyperTransportError, JwtValidator, KeySource,
};

use crate::Outcome;
use crate::configuration::{load, reference_schema};

/// The line of a token file that cannot be read (IDN-13.4).
pub const TOKEN_FILE_UNREADABLE: &str = "token file cannot be read\n";

/// Runs the simulator with the configuration `files` and the token of `token_file`. Keys are
/// fetched as `serve` fetches them.
pub fn run(files: &[PathBuf], token_file: &Path) -> Outcome {
    let configuration = match load(files, &reference_schema().schema) {
        Ok(configuration) => configuration,
        Err(report) => return Outcome::new(report.text(), 1),
    };
    let Some(token) = read_token(token_file) else {
        return Outcome::new(TOKEN_FILE_UNREADABLE.to_owned(), 1);
    };
    let identity = configuration.identity;
    let mode = identity.installation_transport();
    let transport = match HyperTransport::new(mode, identity.tls_trust_bundle()) {
        Ok(transport) => transport,
        Err(error) => return Outcome::new(transport_line(error), 1),
    };
    let clock = SystemClock::new();
    let now = clock.now_utc();
    let keys = FetchedKeySource::new(&identity, transport, clock, mode);
    explain(&JwtValidator::new(identity, keys), &token, now)
}

/// The line of an HTTPS client that cannot be built: the code of the operator's authorities
/// with its message (IDN-2.4a), or `ACC_INTERNAL` for those of the platform.
fn transport_line(error: HyperTransportError) -> String {
    match error.startup_code() {
        Some(code) => format!("{}: {}\n", code.text(), code.message()),
        None => "ACC_INTERNAL: cannot read the certificate authorities\n".to_owned(),
    }
}

/// The token of `path`, without one final line break (`\n` or `\r\n`); `None` when the file
/// cannot be read or is not UTF-8.
pub fn read_token(path: &Path) -> Option<AccessToken> {
    let mut text = String::from_utf8(std::fs::read(path).ok()?).ok()?;
    if text.ends_with('\n') {
        text.pop();
        if text.ends_with('\r') {
            text.pop();
        }
    }
    Some(AccessToken::new(text))
}

/// The output of the simulator for `token` at `now`, with exit status 0 for a valid token and 1
/// otherwise (IDN-13.4). It validates as a door without `DPoP` (IDN-10.4).
pub fn explain<S: KeySource>(
    validator: &JwtValidator<S>,
    token: &AccessToken,
    now: UtcTimestamp,
) -> Outcome {
    let mut text = String::new();
    match validator.validate(token, None, now) {
        Ok(validated) => {
            for check in Check::ALL {
                let _ = writeln!(text, "ok {}", check.name());
            }
            text.push_str(&lines::identity_lines(&validated));
            Outcome::new(text, 0)
        }
        Err(rejection) => {
            let failed = Check::of(rejection);
            for check in Check::ALL.into_iter().take_while(|check| *check < failed) {
                let _ = writeln!(text, "ok {}", check.name());
            }
            let _ = writeln!(text, "FAIL {} {}", failed.name(), rejection.code());
            Outcome::new(text, 1)
        }
    }
}

#[cfg(test)]
mod tests;
