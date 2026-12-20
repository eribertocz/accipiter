//! `accipiter audit verify` (AUD-8.4, AUD-8.4a): the verification of the audit log without a
//! running Accipiter. It reads the configuration only for its durable and seals places and its
//! secrets directory, trusts only the keys of `--keys`, and writes nothing.
//!
//! It prints one line `open <chain_id>` per open chain, then `intact` (status 0) or
//! `ACC_AUD_INTEGRITY_BROKEN: <kind> <chain_id> <seq>` (or `<kind> seal <seal_seq>`) (status
//! 1). A place that cannot be read prints `ACC_AUD_UNAVAILABLE` (status 1).

use std::fmt::Write as _;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use accipiter_audit::{SealKeySet, verify_places};
use accipiter_contracts::codes::{AlarmCode, ErrorCode};
use accipiter_core::{AuditRange, Clock, Discrepancy, SystemClock, Verification};
use accipiter_storage::places::{PlaceKind, open_place};
use accipiter_storage::secrets::SecretsDirectory;

use crate::configuration::{Configuration, load, reference_schema};

/// What the command prints and the status it exits with.
pub enum Verified {
    /// The lines and the status of a verification that ran, or of a place that could not be read.
    Printed(String, u8),
    /// The key set of `--keys` cannot be read as one: an invalid option (ADM-2.13).
    KeysInvalid,
}

/// Runs the verification of `range` over the installation of `config`, with the trusted keys of
/// the file `keys` (AUD-8.4a).
pub fn run(config: &Path, keys: &Path, range: &AuditRange) -> Verified {
    let Some(trusted) = std::fs::read(keys)
        .ok()
        .and_then(|bytes| SealKeySet::from_jwks(&bytes).ok())
    else {
        return Verified::KeysInvalid;
    };
    let configuration = match load(&[PathBuf::from(config)], &reference_schema().schema) {
        Ok(configuration) => configuration,
        Err(report) => return Verified::Printed(report.text(), 1),
    };
    let unavailable = || Verified::Printed(format!("{}\n", ErrorCode::AudUnavailable.text()), 1);
    let Ok(runtime) = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
    else {
        return unavailable();
    };
    match runtime.block_on(verify(&configuration, &trusted, range)) {
        Some(verification) => {
            let status = u8::from(verification.discrepancy.is_some());
            Verified::Printed(lines(&verification), status)
        }
        None => unavailable(),
    }
}

/// The verification over the durable and seals places of `configuration`; `None` when a place
/// cannot be opened or read.
async fn verify(
    configuration: &Configuration,
    keys: &SealKeySet,
    range: &AuditRange,
) -> Option<Verification> {
    let secrets = SecretsDirectory::open(configuration.secrets_directory.as_deref()?).ok()?;
    let clock: Arc<dyn Clock> = Arc::new(SystemClock::new());
    let storage = &configuration.startup.storage;
    let durable = open_place(PlaceKind::Durable, storage, &secrets, Arc::clone(&clock))
        .await
        .ok()?;
    let seals = open_place(PlaceKind::Seals, storage, &secrets, clock)
        .await
        .ok()?;
    verify_places(&durable, &seals, keys, range).await.ok()
}

/// The lines of `verification` (AUD-8.4a).
fn lines(verification: &Verification) -> String {
    let mut text = String::new();
    for chain_id in &verification.open_chains {
        let _ = writeln!(text, "open {chain_id}");
    }
    match &verification.discrepancy {
        None => text.push_str("intact\n"),
        Some(discrepancy) => {
            let code = AlarmCode::AudIntegrityBroken.text();
            let _ = match discrepancy {
                Discrepancy::Record {
                    kind,
                    chain_id,
                    seq,
                } => writeln!(text, "{code}: {} {chain_id} {seq}", kind.name()),
                Discrepancy::Seal { kind, seal_seq } => {
                    writeln!(text, "{code}: {} seal {seal_seq}", kind.name())
                }
            };
        }
    }
    text
}

#[cfg(test)]
mod tests {
    use super::*;
    use accipiter_core::DiscrepancyKind;

    #[test]
    fn aud_8_4a_the_lines_name_the_open_chains_then_the_answer() {
        let broken = Verification {
            discrepancy: Some(Discrepancy::Seal {
                kind: DiscrepancyKind::SealSignature,
                seal_seq: 3,
            }),
            open_chains: vec!["a".to_owned(), "b".to_owned()],
        };
        assert_eq!(
            lines(&broken),
            "open a\nopen b\nACC_AUD_INTEGRITY_BROKEN: seal_signature seal 3\n"
        );
        let record = Verification {
            discrepancy: Some(Discrepancy::Record {
                kind: DiscrepancyKind::SequenceGap,
                chain_id: "a".to_owned(),
                seq: 9,
            }),
            open_chains: Vec::new(),
        };
        assert_eq!(
            lines(&record),
            "ACC_AUD_INTEGRITY_BROKEN: sequence_gap a 9\n"
        );
        let intact = Verification {
            discrepancy: None,
            open_chains: Vec::new(),
        };
        assert_eq!(lines(&intact), "intact\n");
    }
}
