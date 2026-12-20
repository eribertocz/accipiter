//! `accipiter receipt verify --receipt <file> --keys <file> [--result <file>]` (RCP-6.3,
//! RCP-6.3a): a receipt checked offline, from local files only and without a token (ADM-1.5).
//!
//! It prints one line per check: the signature, then, when the signature is valid, the key and,
//! with `--result`, the fingerprint. Without the audit log it cannot apply the audit-link
//! condition of RCP-6.2a, so any revoked key prints `key: revoked`. It exits 0 when every line is
//! the positive one, 1 otherwise. A file that cannot be read prints `ACC_RCP_MALFORMED: <option>`
//! and exits 1: the receipt file must hold a compact JWS (one final line break is ignored), the
//! keys file a JWKS document of receipt keys, and the result file an Arrow IPC stream.

use std::fmt::Write as _;
use std::path::Path;

use accipiter_core::interfaces::KeyStanding;
use accipiter_receipt::{
    CompactReceipt, PublishedKeys, VerifiedReceipt, stream_has_fingerprint, verify_receipt,
};

use crate::command_line::ReceiptFiles;

/// What the command prints and the status it exits with.
pub struct Printed {
    /// The lines, each ended by a line break.
    pub text: String,
    /// The exit status.
    pub status: u8,
}

/// The lines and the status of `receipt verify` over `files`.
pub fn run(files: &ReceiptFiles) -> Printed {
    match verify(files) {
        Ok(printed) => printed,
        Err(option) => Printed {
            text: format!("ACC_RCP_MALFORMED: {option}\n"),
            status: 1,
        },
    }
}

/// The lines of the checks, or the option of the first file that cannot be read.
fn verify(files: &ReceiptFiles) -> Result<Printed, &'static str> {
    let receipt_text = read_text(&files.receipt).ok_or("--receipt")?;
    let receipt = CompactReceipt::parse(&receipt_text).ok_or("--receipt")?;
    let keys = std::fs::read(&files.keys).map_err(|_| "--keys")?;
    let keys = PublishedKeys::from_jwks(&keys).ok_or("--keys")?;
    let result = match &files.result {
        Some(path) => Some(std::fs::read(path).map_err(|_| "--result")?),
        None => None,
    };
    let verified = match verify_receipt(&receipt, &keys) {
        Ok(verified) => verified,
        Err(reason) => {
            return Ok(Printed {
                text: format!("signature: invalid ({})\n", reason.name()),
                status: 1,
            });
        }
    };
    let matches = match &result {
        Some(bytes) => Some(fingerprint_matches(bytes, &verified)?),
        None => None,
    };
    Ok(lines(&verified, matches))
}

/// The text of `path` without one final line break.
fn read_text(path: &Path) -> Option<String> {
    let mut text = std::fs::read_to_string(path).ok()?;
    if text.ends_with('\n') {
        text.pop();
        if text.ends_with('\r') {
            text.pop();
        }
    }
    Some(text)
}

/// Whether the result `bytes` has the fingerprint of `verified` (RCP-3).
fn fingerprint_matches(bytes: &[u8], verified: &VerifiedReceipt) -> Result<bool, &'static str> {
    let fingerprint = verified.receipt.result.fingerprint.as_str();
    stream_has_fingerprint(bytes, fingerprint).map_err(|_| "--result")
}

/// The lines of a receipt whose signature is valid: the key, then the fingerprint if compared.
fn lines(verified: &VerifiedReceipt, matches: Option<bool>) -> Printed {
    let (key, in_force) = match verified.standing {
        KeyStanding::InForce => ("in force", true),
        KeyStanding::Revoked | KeyStanding::RevokedLater => ("revoked", false),
        KeyStanding::BeforeItSigned => ("not in force", false),
    };
    let mut text = format!("signature: valid\nkey: {key}\n");
    if let Some(matches) = matches {
        let word = if matches { "matches" } else { "differs" };
        let _ = writeln!(text, "fingerprint: {word}");
    }
    let positive = in_force && matches.unwrap_or(true);
    Printed {
        text,
        status: u8::from(!positive),
    }
}
