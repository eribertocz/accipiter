//! The file `identity/issuers.json` (AUD-3.6): the hash and the compared fields of the issuers,
//! then either the `chain_id` and `seq` of the record that recorded them, or, for a claim,
//! `claimed_at` and the issuers last recorded before it, from which its record is computed by
//! whichever replica writes it.

use std::num::NonZeroU64;

use accipiter_identity::ComparedIssuers;
use accipiter_ports::{UtcTimestamp, parse_instant};
use serde_json::{Map, Value};

use super::IssuersNotRecorded;

/// What follows the issuers in the file.
enum State {
    /// Recorded by the record `seq` of the chain `chain_id`.
    Recorded {
        /// `chain_id`.
        chain_id: String,
        /// `seq`.
        seq: NonZeroU64,
    },
    /// Claimed at `claimed_at`, with the issuers last recorded before the claim.
    Claimed {
        /// `claimed_at`.
        claimed_at: UtcTimestamp,
        /// `previous`.
        previous: ComparedIssuers,
    },
}

/// The content of the file.
pub(super) struct IssuersFile {
    hash: String,
    issuers: ComparedIssuers,
    state: State,
}

impl IssuersFile {
    /// The claim of `issuers` of hash `hash` at `now`, whose issuers last recorded are
    /// `previous`.
    pub(super) fn claim(
        hash: &str,
        issuers: &ComparedIssuers,
        previous: &ComparedIssuers,
        now: UtcTimestamp,
    ) -> Self {
        Self {
            hash: hash.to_owned(),
            issuers: issuers.clone(),
            state: State::Claimed {
                claimed_at: now,
                previous: previous.clone(),
            },
        }
    }

    /// `issuers` of hash `hash`, recorded by the record `seq` of the chain `chain_id`.
    pub(super) fn recorded(
        hash: &str,
        issuers: &ComparedIssuers,
        chain_id: &str,
        seq: NonZeroU64,
    ) -> Self {
        Self {
            hash: hash.to_owned(),
            issuers: issuers.clone(),
            state: State::Recorded {
                chain_id: chain_id.to_owned(),
                seq,
            },
        }
    }

    /// The hash of the compared fields.
    pub(super) fn hash(&self) -> &str {
        &self.hash
    }

    /// `claimed_at`, for a claim.
    pub(super) const fn claimed_at(&self) -> Option<UtcTimestamp> {
        match &self.state {
            State::Recorded { .. } => None,
            State::Claimed { claimed_at, .. } => Some(*claimed_at),
        }
    }

    /// The issuers last recorded: those of the file, or, for a claim, those before it.
    pub(super) fn last_recorded(self) -> ComparedIssuers {
        match self.state {
            State::Recorded { .. } => self.issuers,
            State::Claimed { previous, .. } => previous,
        }
    }

    /// The file as JSON.
    ///
    /// # Errors
    ///
    /// [`IssuersNotRecorded`] when it cannot be written as JSON.
    pub(super) fn bytes(&self) -> Result<Vec<u8>, IssuersNotRecorded> {
        let issuers = |issuers| serde_json::to_value(issuers).map_err(|_| IssuersNotRecorded);
        let mut document = Map::new();
        document.insert("hash".to_owned(), Value::from(self.hash.as_str()));
        document.insert("issuers".to_owned(), issuers(&self.issuers)?);
        match &self.state {
            State::Recorded { chain_id, seq } => {
                document.insert("chain_id".to_owned(), Value::from(chain_id.as_str()));
                document.insert("seq".to_owned(), Value::from(seq.get()));
            }
            State::Claimed {
                claimed_at,
                previous,
            } => {
                let instant = claimed_at.rfc3339_microseconds();
                document.insert("claimed_at".to_owned(), Value::from(instant));
                document.insert("previous".to_owned(), issuers(previous)?);
            }
        }
        serde_json::to_vec(&document).map_err(|_| IssuersNotRecorded)
    }

    /// The file `bytes`.
    ///
    /// # Errors
    ///
    /// [`IssuersNotRecorded`] when it does not hold what this module writes.
    pub(super) fn read(bytes: &[u8]) -> Result<Self, IssuersNotRecorded> {
        let document: Map<String, Value> =
            serde_json::from_slice(bytes).map_err(|_| IssuersNotRecorded)?;
        let text = |name: &str| document.get(name).and_then(Value::as_str);
        let issuers = |name: &str| -> Result<ComparedIssuers, IssuersNotRecorded> {
            let value = document.get(name).cloned().ok_or(IssuersNotRecorded)?;
            serde_json::from_value(value).map_err(|_| IssuersNotRecorded)
        };
        let hash = text("hash").ok_or(IssuersNotRecorded)?.to_owned();
        let seq = document
            .get("seq")
            .and_then(Value::as_u64)
            .and_then(NonZeroU64::new);
        let state = match (text("chain_id"), seq, text("claimed_at")) {
            (Some(chain_id), Some(seq), None) => State::Recorded {
                chain_id: chain_id.to_owned(),
                seq,
            },
            (None, None, Some(claimed_at)) => State::Claimed {
                claimed_at: parse_instant(claimed_at).ok_or(IssuersNotRecorded)?,
                previous: issuers("previous")?,
            },
            _ => return Err(IssuersNotRecorded),
        };
        Ok(Self {
            hash,
            issuers: issuers("issuers")?,
            state,
        })
    }
}
