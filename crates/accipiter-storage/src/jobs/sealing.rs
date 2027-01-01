//! The encryption of every object of a job (JOB-1.4a): a readable header with the format, the
//! identifier of the key and the nonce, and then the ciphertext with its tag. No key appears in a
//! `Debug` form, a log or an error (ENG-3.10).

use std::fmt;

use accipiter_contracts::RequestId;
use accipiter_contracts::canonical::canonical_json;
use aws_lc_rs::aead::{AES_256_GCM, Aad, LessSafeKey, NONCE_LEN, Nonce, UnboundKey};
use aws_lc_rs::digest::{SHA256, digest};
use serde_json::json;

/// The first bytes of every object.
const MAGIC: &[u8] = b"ACCJOB";

/// The format of the objects this version writes and reads.
const FORMAT: u8 = 1;

/// The text that precedes the key where its identifier is computed.
const IDENTIFIED: &[u8] = b"accipiter-jobs-key";

/// The bytes of the identifier of a key.
const IDENTIFIER: usize = 8;

/// The bytes before the ciphertext.
const HEADER: usize = MAGIC.len() + 1 + IDENTIFIER + NONCE_LEN;

/// The random bytes of one object, never used again with the same key.
pub(super) type NonceBytes = [u8; NONCE_LEN];

/// The key that encrypts everything of the jobs, `jobs.encryption_key`, used for nothing else
/// (JOB-1.4a).
pub struct JobKey {
    key: LessSafeKey,
    identifier: [u8; IDENTIFIER],
}

/// Which object of a job one is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum JobObject {
    /// What it asks.
    Request,
    /// Its state.
    State,
    /// The part of `number` of the result of the run `run`.
    Part { run: u32, number: u64 },
}

impl JobKey {
    /// The key of the 32 bytes `bytes`; `None` when the cipher refuses it.
    #[must_use]
    pub fn new(bytes: &[u8; 32]) -> Option<Self> {
        let key = LessSafeKey::new(UnboundKey::new(&AES_256_GCM, bytes).ok()?);
        let hash = digest(&SHA256, &[IDENTIFIED, bytes].concat());
        let identifier = hash.as_ref().first_chunk().copied()?;
        Some(Self { key, identifier })
    }

    fn header(&self, nonce: &NonceBytes) -> Vec<u8> {
        [MAGIC, &[FORMAT], &self.identifier, nonce].concat()
    }

    /// `content` sealed with `nonce` as the `object` of the job `job_id`.
    pub(super) fn seal(
        &self,
        content: &[u8],
        nonce: NonceBytes,
        job_id: RequestId,
        object: JobObject,
    ) -> Option<Vec<u8>> {
        let mut sealed = self.header(&nonce);
        sealed.reserve(content.len() + AES_256_GCM.tag_len());
        sealed.extend_from_slice(content);
        let nonce = Nonce::assume_unique_for_key(nonce);
        let clear = sealed.get_mut(HEADER..)?;
        let bound = associated(job_id, object)?;
        let tag = self.key.seal_in_place_separate_tag(nonce, bound, clear);
        sealed.extend_from_slice(tag.ok()?.as_ref());
        Some(sealed)
    }

    /// The content of `sealed`, verified whole as the `object` of the job `job_id`; `None` when
    /// anything in it is not what was written there.
    pub(super) fn open(
        &self,
        mut sealed: Vec<u8>,
        job_id: RequestId,
        object: JobObject,
    ) -> Option<Vec<u8>> {
        let (header, content) = sealed.split_at_mut_checked(HEADER)?;
        let nonce = *header.last_chunk::<NONCE_LEN>()?;
        if *header != *self.header(&nonce) {
            return None;
        }
        let nonce = Nonce::assume_unique_for_key(nonce);
        let opened = self
            .key
            .open_in_place(nonce, associated(job_id, object)?, content);
        let length = opened.ok()?.len();
        sealed.drain(..HEADER);
        sealed.truncate(length);
        Some(sealed)
    }
}

impl fmt::Debug for JobKey {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("JobKey(..)")
    }
}

/// What binds an object to its job, its kind and its number (JOB-1.4a).
fn associated(job_id: RequestId, object: JobObject) -> Option<Aad<String>> {
    let (kind, run, number) = match object {
        JobObject::Request => ("request", 0, 0),
        JobObject::State => ("state", 0, 0),
        JobObject::Part { run, number } => ("part", run, number),
    };
    let bound = json!({
        "format": FORMAT,
        "job": job_id.to_string(),
        "kind": kind,
        "number": number,
        "run": run,
    });
    canonical_json(&bound).ok().map(Aad::from)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn job_1_4a_an_object_opens_only_as_itself_and_with_its_key() {
        let key = JobKey::new(&[9; 32]).unwrap();
        let job = RequestId::parse("01890a5d-ac96-774b-bcce-b302099a8057").unwrap();
        let other = RequestId::parse("01890a5d-ac96-774b-bcce-b302099a8058").unwrap();
        let part = |run, number| JobObject::Part { run, number };
        let sealed = key.seal(b"content", [7; 12], job, part(1, 2)).unwrap();
        assert!(!sealed.windows(7).any(|window| window == b"content"));
        let open = |key: &JobKey, job, object| key.open(sealed.clone(), job, object);
        assert_eq!(open(&key, job, part(1, 2)).unwrap(), b"content");
        assert_eq!(open(&key, other, part(1, 2)), None);
        assert_eq!(open(&key, job, part(1, 3)), None);
        assert_eq!(open(&key, job, part(2, 2)), None);
        assert_eq!(open(&key, job, JobObject::State), None);
        let another = JobKey::new(&[8; 32]).unwrap();
        assert_eq!(open(&another, job, part(1, 2)), None);
        for index in 0..sealed.len() {
            let mut changed = sealed.clone();
            changed[index] ^= 1;
            assert_eq!(key.open(changed, job, part(1, 2)), None, "{index}");
        }
        assert_eq!(key.open(sealed[..HEADER].to_vec(), job, part(1, 2)), None);
        assert_eq!(key.open(Vec::new(), job, part(1, 2)), None);
        assert_eq!(format!("{key:?}"), "JobKey(..)");
    }
}
