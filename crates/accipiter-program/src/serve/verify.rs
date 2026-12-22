//! `accipiter audit verify` (AUD-8.4, AUD-8.4a): the verification of the audit log without a
//! running Accipiter. It reads the configuration only for its durable and seals places, the copy
//! of its seals (OPS-2.12), its time-stamp services (AUD-7.5) and its secrets directory, trusts
//! only the keys of `--keys`, and writes nothing.
//!
//! It prints one line `open <chain_id>` per open chain, one line `timestamp_invalid <seal_seq>
//! <service>` and one line `timestamp_missing <seal_seq> <service>` per entry of the report of
//! the time stamps, which do not change the status (AUD-7.8), then `intact` (status 0) or
//! `ACC_AUD_INTEGRITY_BROKEN: <kind> <chain_id> <seq>` (or `<kind> seal <seal_seq>`) (status
//! 1). A place that cannot be read prints `ACC_AUD_UNAVAILABLE` (status 1).

use std::fmt::Write as _;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use accipiter_audit::{SealCopy, SealKeySet, VerifySources, verify_installation};
use accipiter_contracts::codes::{AlarmCode, ErrorCode};
use accipiter_core::{AuditRange, Clock, Discrepancy, SystemClock, Verification};
use accipiter_storage::places::{PlaceKind, open_place};
use accipiter_storage::secrets::SecretReader;

use super::timestamps::declared_services;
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
    let Some(trusted) = key_set(keys) else {
        return Verified::KeysInvalid;
    };
    let configuration = match load(&[PathBuf::from(config)], &reference_schema().schema) {
        Ok(configuration) => configuration,
        Err(report) => return Verified::Printed(report.text(), 1),
    };
    printed(verify(&configuration, &trusted, range))
}

/// The key set of the file `keys`, `None` when it cannot be read as one.
pub(super) fn key_set(keys: &Path) -> Option<SealKeySet> {
    let bytes = std::fs::read(keys).ok()?;
    SealKeySet::from_jwks(&bytes).ok()
}

/// Runs `verification` to its end and gives its lines and status, or those of a place that could
/// not be read when it gives `None`.
pub(super) fn printed(verification: impl Future<Output = Option<Verification>>) -> Verified {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build();
    match runtime
        .ok()
        .and_then(|runtime| runtime.block_on(verification))
    {
        Some(verification) => {
            let status = u8::from(verification.discrepancy.is_some());
            Verified::Printed(lines(&verification), status)
        }
        None => Verified::Printed(format!("{}\n", ErrorCode::AudUnavailable.text()), 1),
    }
}

/// The verification over the durable and seals places of `configuration`, the copy of its
/// seals by the system clock and its seal interval, and its time-stamp services; `None` when a
/// place cannot be opened or read, or a certificate cannot be read.
async fn verify(
    configuration: &Configuration,
    keys: &SealKeySet,
    range: &AuditRange,
) -> Option<Verification> {
    let secrets = SecretReader::declared(configuration.secrets_directory.as_deref()).ok()?;
    let clock: Arc<dyn Clock> = Arc::new(SystemClock::new());
    let startup = &configuration.startup;
    let storage = &startup.storage;
    let open = |kind| open_place(kind, storage, &secrets, Arc::clone(&clock));
    let durable = open(PlaceKind::Durable).await.ok()?;
    let seals = open(PlaceKind::Seals).await.ok()?;
    let copy = match storage.seals_copy {
        Some(_) => Some(open(PlaceKind::SealsCopy).await.ok()?),
        None => None,
    };
    let services = declared_services(&startup.audit_timestamps, &secrets).ok()?;
    let sources = VerifySources {
        copy: copy.as_ref().map(|place| SealCopy {
            place,
            now: clock.now_utc(),
            interval: startup.audit_seals.interval(),
        }),
        services: &services,
    };
    verify_installation(&durable, &seals, &sources, keys, range)
        .await
        .ok()
}

/// The lines of `verification` (AUD-8.4a).
fn lines(verification: &Verification) -> String {
    let mut text = String::new();
    for chain_id in &verification.open_chains {
        let _ = writeln!(text, "open {chain_id}");
    }
    let report = &verification.timestamps;
    for (word, entries) in [
        ("timestamp_invalid", &report.invalid),
        ("timestamp_missing", &report.missing),
    ] {
        for entry in entries {
            let _ = writeln!(text, "{word} {} {}", entry.seal_seq, entry.service);
        }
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
    fn aud_8_4a_aud_7_8_test_case_20_the_time_stamps_come_before_the_answer() {
        let entry = |seal_seq, service: &str| accipiter_core::TimestampEntry {
            seal_seq,
            service: service.to_owned(),
        };
        let intact = Verification {
            discrepancy: None,
            open_chains: vec!["a".to_owned()],
            timestamps: accipiter_core::TimestampReport {
                invalid: vec![entry(4, "tsa-a")],
                missing: vec![entry(3, "tsa-b")],
            },
        };
        assert_eq!(
            lines(&intact),
            "open a\ntimestamp_invalid 4 tsa-a\ntimestamp_missing 3 tsa-b\nintact\n"
        );
    }

    #[test]
    fn aud_8_4a_the_lines_name_the_open_chains_then_the_answer() {
        let broken = Verification {
            discrepancy: Some(Discrepancy::Seal {
                kind: DiscrepancyKind::SealSignature,
                seal_seq: 3,
            }),
            open_chains: vec!["a".to_owned(), "b".to_owned()],
            timestamps: accipiter_core::TimestampReport::default(),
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
            timestamps: accipiter_core::TimestampReport::default(),
        };
        assert_eq!(
            lines(&record),
            "ACC_AUD_INTEGRITY_BROKEN: sequence_gap a 9\n"
        );
        let intact = Verification {
            discrepancy: None,
            open_chains: Vec::new(),
            timestamps: accipiter_core::TimestampReport::default(),
        };
        assert_eq!(lines(&intact), "intact\n");
    }
}
