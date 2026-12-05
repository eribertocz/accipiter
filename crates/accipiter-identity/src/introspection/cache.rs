//! The answers of an introspection endpoint kept in memory (IDN-9.2).
//!
//! An entry is keyed by the SHA-256 of the token, never by the token (IDN-9.5, IDN-1.7). It is
//! kept for at most `cache_seconds` and never past the `exp` of the token. Deleting it changes
//! no result (PRI-14).

use std::collections::BTreeMap;
use std::sync::Mutex;

use accipiter_ports::UtcTimestamp;
use aws_lc_rs::digest::{SHA256, digest};

/// The largest number of entries; a full cache, once its passed entries are forgotten, keeps
/// no new answer, which only costs a call (PRI-13, PRI-14).
const MAXIMUM_ENTRIES: usize = 65_536;

/// Nanoseconds in a second.
const NANOSECONDS_PER_SECOND: i128 = 1_000_000_000;

/// The SHA-256 of a token.
pub(crate) type TokenKey = [u8; 32];

/// The key of `token` in the cache: its SHA-256.
pub(crate) fn token_key(token: &str) -> TokenKey {
    let mut key = [0; 32];
    key.copy_from_slice(digest(&SHA256, token.as_bytes()).as_ref());
    key
}

/// One answer, with the instant, in Unix nanoseconds, from which it is no longer used.
#[derive(Clone, Copy, Debug)]
struct Entry {
    active: bool,
    until: i128,
}

/// The answers of one endpoint.
#[derive(Debug)]
pub(crate) struct AnswerCache {
    seconds: u64,
    entries: Mutex<BTreeMap<TokenKey, Entry>>,
}

impl AnswerCache {
    /// A cache that keeps each answer for `seconds`; 0 keeps nothing (IDN-9.2).
    pub(crate) const fn new(seconds: u64) -> Self {
        Self {
            seconds,
            entries: Mutex::new(BTreeMap::new()),
        }
    }

    /// The answer kept for `key` at `now`, if any.
    pub(crate) fn answer(&self, key: &TokenKey, now: UtcTimestamp) -> Option<bool> {
        if self.seconds == 0 {
            return None;
        }
        let entries = self.entries.lock().ok()?;
        entries
            .get(key)
            .filter(|entry| now.unix_nanoseconds() < entry.until)
            .map(|entry| entry.active)
    }

    /// Keeps `active` for `key`, received at `now`, until `cache_seconds` later or `expires_at`,
    /// whichever comes first.
    pub(crate) fn keep(
        &self,
        key: TokenKey,
        active: bool,
        now: UtcTimestamp,
        expires_at: UtcTimestamp,
    ) {
        let now = now.unix_nanoseconds();
        let window = i128::from(self.seconds).saturating_mul(NANOSECONDS_PER_SECOND);
        let until = now
            .saturating_add(window)
            .min(expires_at.unix_nanoseconds());
        if until <= now {
            return;
        }
        let Ok(mut entries) = self.entries.lock() else {
            return;
        };
        if entries.len() >= MAXIMUM_ENTRIES {
            entries.retain(|_, entry| entry.until > now);
        }
        if entries.len() < MAXIMUM_ENTRIES || entries.contains_key(&key) {
            entries.insert(key, Entry { active, until });
        }
    }

    #[cfg(test)]
    fn keys(&self) -> Vec<TokenKey> {
        self.entries.lock().unwrap().keys().copied().collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(seconds: i64) -> UtcTimestamp {
        UtcTimestamp::from_unix_nanoseconds(i128::from(seconds) * NANOSECONDS_PER_SECOND)
    }

    #[test]
    fn idn_9_2_with_zero_seconds_nothing_is_kept() {
        let cache = AnswerCache::new(0);
        let key = token_key("token");
        cache.keep(key, true, at(0), at(600));
        assert_eq!(cache.answer(&key, at(0)), None);
        assert_eq!(cache.keys().len(), 0);
    }

    #[test]
    fn idn_9_2_an_answer_is_kept_for_cache_seconds() {
        let cache = AnswerCache::new(60);
        let key = token_key("token");
        cache.keep(key, false, at(0), at(600));
        assert_eq!(cache.answer(&key, at(59)), Some(false));
        assert_eq!(cache.answer(&key, at(60)), None);
    }

    #[test]
    fn idn_9_5_an_answer_never_outlives_exp() {
        let cache = AnswerCache::new(600);
        let key = token_key("token");
        cache.keep(key, true, at(0), at(30));
        assert_eq!(cache.answer(&key, at(29)), Some(true));
        assert_eq!(cache.answer(&key, at(30)), None);
        let expired = token_key("expired");
        cache.keep(expired, true, at(40), at(30));
        assert_eq!(cache.answer(&expired, at(40)), None);
    }

    #[test]
    fn idn_9_5_the_key_is_the_sha_256_of_the_token_never_the_token() {
        let cache = AnswerCache::new(60);
        cache.keep(token_key("abc"), true, at(0), at(600));
        let expected = [
            0xba, 0x78, 0x16, 0xbf, 0x8f, 0x01, 0xcf, 0xea, 0x41, 0x41, 0x40, 0xde, 0x5d, 0xae,
            0x22, 0x23, 0xb0, 0x03, 0x61, 0xa3, 0x96, 0x17, 0x7a, 0x9c, 0xb4, 0x10, 0xff, 0x61,
            0xf2, 0x00, 0x15, 0xad,
        ];
        assert_eq!(cache.keys(), [expected]);
    }

    #[test]
    fn idn_9_2_a_full_cache_forgets_passed_entries_and_keeps_no_more() {
        let cache = AnswerCache::new(60);
        for index in 0..MAXIMUM_ENTRIES {
            cache.keep(token_key(&index.to_string()), true, at(0), at(600));
        }
        let late = token_key("late");
        cache.keep(late, true, at(1), at(600));
        assert_eq!(cache.answer(&late, at(1)), None);
        cache.keep(late, true, at(61), at(600));
        assert_eq!(cache.answer(&late, at(61)), Some(true));
        assert_eq!(cache.keys().len(), 1);
    }
}
