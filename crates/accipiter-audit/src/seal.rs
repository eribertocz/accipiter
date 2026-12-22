//! The seals of the audit log (AUD-7.1 to AUD-7.4, AUD-7.6): signed statements of the last
//! record of every chain, stored apart from the log so that a chain rewritten whole is
//! detected.
//!
//! Every `audit.seal_interval_seconds` and on shutdown, the [`Sealer`] of a replica reads the
//! seals stored since its last round and the last group of every chain of the durable place,
//! and stores one seal of every chain with records after the seals: the object
//! `seals/<seal number>.json` of the seals place, written only if absent (AUD-7.1a). When
//! another replica stored a seal since its last round, the interval is sealed and it stores
//! none (AUD-7.6). When the seal cannot be stored, it raises the alarm of the seal delay and
//! tries again at the next round, reporting the alarm and the delay to its [`SealingMonitor`];
//! past `audit.seal_max_delay_seconds` without a stored seal,
//! the audit log answers `ACC_AUD_UNAVAILABLE` and is not ready (AUD-7.4, AUD-1.2).

mod base64;
mod document;
mod heads;
mod key;
mod monitor;
mod public_key;
mod sealer;
mod settings;
mod state;
mod watch;

pub(crate) use base64::decode as decode_base64;
pub(crate) use document::{
    PREFIX as SEALS, number_of, read, seal_key, seals_prefix, timestamp_key, timestamp_of,
};
pub use key::{SealKey, SealKeyRejected};
pub use monitor::SealingMonitor;
pub use public_key::{KeySetRejected, SealKeySet, publish_seal_key};
pub(crate) use public_key::{PREFIX as PUBLIC_KEYS, is_public_key};
pub use sealer::{SealRound, Sealer};
pub use settings::SealSettings;
pub(crate) use watch::SealWatch;
