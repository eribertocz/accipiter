//! `accipiter receipt verify [--receipt <file>] --keys <file> [--result <file>]` (RCP-6.3,
//! RCP-6.3a): a receipt checked offline, from local files only and without a token (ADM-1.5).
//! Without `--receipt` it is the one inside the exported file of `--result` (RCP-7.4).
//!
//! It prints one line per check: the signature, then, when the signature is valid, the key and,
//! with `--result`, the fingerprint. Without the audit log it cannot apply the audit-link
//! condition of RCP-6.2a, so any revoked key prints `key: revoked`. It exits 0 when every line is
//! the positive one, 1 otherwise. A file that cannot be read prints `ACC_RCP_MALFORMED: <option>`
//! and exits 1: the receipt file must hold a compact JWS (one final line break is ignored), the
//! keys file a JWKS document of receipt keys, and the result file an Arrow IPC stream or an exported
//! Parquet or Arrow file.

use std::fmt::Write as _;
use std::fs::File;
use std::path::Path;

use accipiter_core::interfaces::KeyStanding;
use accipiter_receipt::{
    CompactReceipt, FingerprintCheck, PublishedKeys, SavedResult, VerifiedReceipt, verify_receipt,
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
    let result = files
        .result
        .as_deref()
        .map(|path| saved_result(path).ok_or("--result"));
    let (text, option) = match (&files.receipt, &result) {
        (Some(path), _) => (read_text(path), "--receipt"),
        (None, Some(Ok(result))) => (result.receipt(), "--result"),
        (None, _) => (None, "--result"),
    };
    let text = text.ok_or(option)?;
    let receipt = CompactReceipt::parse(&text).ok_or(option)?;
    let keys = std::fs::read(&files.keys).map_err(|_| "--keys")?;
    let keys = PublishedKeys::from_jwks(&keys).ok_or("--keys")?;
    let result = result.transpose()?;
    let verified = match verify_receipt(&receipt, &keys) {
        Ok(verified) => verified,
        Err(reason) => {
            return Ok(Printed {
                text: format!("signature: invalid ({})\n", reason.name()),
                status: 1,
            });
        }
    };
    let fingerprint = match &result {
        Some(result) => Some(fingerprint_check(result, &verified)?),
        None => None,
    };
    Ok(lines(&verified, fingerprint))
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

/// The result in the file `path`, if it can be read.
fn saved_result(path: &Path) -> Option<SavedResult> {
    SavedResult::open(File::open(path).ok()?).ok()
}

/// How the fingerprint of `verified` stands with that of `result` (RCP-3).
fn fingerprint_check(
    result: &SavedResult,
    verified: &VerifiedReceipt,
) -> Result<FingerprintCheck, &'static str> {
    let fingerprint = verified.receipt.result.fingerprint.as_str();
    let check = result.check_fingerprint(fingerprint);
    check.map_err(|_| "--result")
}

/// The lines of a receipt whose signature is valid: the key, then the fingerprint if compared.
fn lines(verified: &VerifiedReceipt, fingerprint: Option<FingerprintCheck>) -> Printed {
    let (key, in_force) = match verified.standing {
        KeyStanding::InForce => ("in force", true),
        KeyStanding::Revoked | KeyStanding::RevokedLater => ("revoked", false),
        KeyStanding::BeforeItSigned => ("not in force", false),
    };
    let mut text = format!("signature: valid\nkey: {key}\n");
    if let Some(check) = fingerprint {
        let word = match check {
            FingerprintCheck::Matches => "matches",
            FingerprintCheck::Differs => "differs",
            FingerprintCheck::AnotherAlgorithm => "another algorithm",
        };
        let _ = writeln!(text, "fingerprint: {word}");
    }
    let positive = in_force && fingerprint.is_none_or(|check| check == FingerprintCheck::Matches);
    Printed {
        text,
        status: u8::from(!positive),
    }
}
