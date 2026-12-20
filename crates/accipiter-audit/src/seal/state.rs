//! What a replica knows of the seals: the last seal number, the hash of its stored bytes, and
//! the last sequence number of each chain that a seal covers (AUD-7.1, AUD-7.1a).

use std::collections::BTreeMap;
use std::num::NonZeroU64;

use accipiter_ports::{AuditError, ObjectStore};

use super::document::{self, ChainHead};
use super::heads::Heads;
use crate::chain::sha256_reference;

/// The seals read or written so far, and the heads of the chains.
#[derive(Debug, Default)]
pub(crate) struct SealState {
    /// The number of the last seal, 0 before the first.
    last_number: u64,
    /// `sha256:` and the SHA-256 of the stored bytes of the last seal (AUD-7.1a).
    pub(crate) last_hash: Option<String>,
    /// The last sequence number each chain is sealed to.
    sealed: BTreeMap<String, u64>,
    /// Whether the seals place was read once.
    loaded: bool,
    /// The last record of every chain.
    pub(crate) heads: Heads,
    /// Whether the alarm of the seal delay is raised and not yet cleared by a stored seal.
    pub(crate) alarmed: bool,
}

impl SealState {
    /// Reads every seal of `seals` after the last one known. Answers whether another replica
    /// stored one since the last read: the first read only learns the seals already there.
    ///
    /// # Errors
    ///
    /// [`AuditError::Unavailable`] when the place cannot be read or a seal does not read as
    /// one: it is never overwritten (AUD-1.3).
    pub(crate) async fn refresh<P: ObjectStore>(&mut self, seals: &P) -> Result<bool, AuditError> {
        let listed = seals
            .list(Some(&document::seals_prefix()?))
            .await
            .map_err(|_| AuditError::Unavailable)?;
        let known = self.last_number;
        let mut read_any = false;
        for number in listed
            .iter()
            .filter_map(|entry| document::number_of(&entry.key))
            .filter(|number| number.get() > known)
        {
            self.read_seal(seals, number).await?;
            read_any = true;
        }
        let others = read_any && self.loaded;
        self.loaded = true;
        Ok(others)
    }

    /// Reads the seal `number`, stored by another replica, and continues after it (AUD-7.1a).
    ///
    /// # Errors
    ///
    /// As [`Self::refresh`].
    pub(crate) async fn read_seal<P: ObjectStore>(
        &mut self,
        seals: &P,
        number: NonZeroU64,
    ) -> Result<(), AuditError> {
        let stored = seals
            .read(&document::seal_key(number)?)
            .await
            .map_err(|_| AuditError::Unavailable)?
            .ok_or(AuditError::Unavailable)?;
        let chains = document::read(&stored.bytes, number).ok_or(AuditError::Unavailable)?;
        self.accept(number, chains, &stored.bytes);
        Ok(())
    }

    /// Notes the seal `number` whose stored bytes are `bytes`, covering `chains`.
    pub(crate) fn accept(
        &mut self,
        number: NonZeroU64,
        chains: impl IntoIterator<Item = (String, u64)>,
        bytes: &[u8],
    ) {
        for (chain_id, seq) in chains {
            let sealed = self.sealed.entry(chain_id).or_insert(0);
            *sealed = (*sealed).max(seq);
        }
        self.last_number = self.last_number.max(number.get());
        self.last_hash = Some(sha256_reference(bytes));
    }

    /// The number of the next seal.
    ///
    /// # Errors
    ///
    /// [`AuditError::Internal`] past the last number a seal can have.
    pub(crate) fn next_number(&self) -> Result<NonZeroU64, AuditError> {
        self.last_number
            .checked_add(1)
            .and_then(NonZeroU64::new)
            .ok_or(AuditError::Internal)
    }

    /// The heads of the chains with records after the seals, in ascending order of
    /// `chain_id` (AUD-7.1).
    pub(crate) fn unsealed(&self) -> Vec<ChainHead> {
        self.heads
            .heads()
            .filter(|head| head.seq > self.sealed.get(&head.chain_id).copied().unwrap_or(0))
            .cloned()
            .collect()
    }
}
