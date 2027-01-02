//! The idempotency keys in the work place (REC-10.3b): `idempotency/<digest>` holds the request
//! that took a key. The digest is the HMAC-SHA-256 of the identity and the key under the owner
//! digest key, and the content holds that of the request, so that neither can be read.

use std::time::Duration;

use accipiter_contracts::RequestId;
use accipiter_ports::{
    Claimed, ConditionalWrite, DatedWorkStore, IdempotencyKeys, KeptKey, KeyClaim, KeyOwner,
    KeyStage, ObjectKey, ObjectStore, PortFuture, StoreError, UtcTimestamp,
};
use serde_json::{Map, Value, json};

use crate::owner_digest::OwnerDigestKey;
use crate::requests::older;

/// The prefix of the keys of the objects.
const PREFIX: &str = "idempotency";

/// How long a key is kept since a request took it (REC-10.6).
const KEPT: Duration = Duration::from_hours(24);

/// How many times a claim starts again when somebody writes the same key meanwhile.
const ATTEMPTS: u32 = 5;

/// The idempotency keys kept in a work place.
#[derive(Debug)]
pub struct WorkIdempotencyKeys<S> {
    store: S,
    digests: OwnerDigestKey,
}

/// What the object of a key holds.
struct Entry {
    request_id: RequestId,
    content: String,
    /// `None` once its request failed or was cancelled: the key is free.
    stage: Option<KeyStage>,
    taken_at: UtcTimestamp,
}

impl<S: ObjectStore> WorkIdempotencyKeys<S> {
    /// The keys kept in `store`, the work place, named with the owner digest key `digests`.
    pub const fn new(store: S, digests: OwnerDigestKey) -> Self {
        Self { store, digests }
    }

    async fn taken(&self, claim: &KeyClaim<'_>) -> Result<Claimed, StoreError> {
        let place = self.place(claim.key)?;
        let entry = self.entry(claim);
        for _ in 0..ATTEMPTS {
            let written = self.store.create(&place, bytes(&entry)).await?;
            if matches!(written, ConditionalWrite::Written(_)) {
                return Ok(Claimed::First);
            }
            let Some(found) = self.store.read(&place).await? else {
                continue;
            };
            let held = parse(&found.bytes).filter(|held| !older(held.taken_at, claim.now, KEPT));
            let Some((held, stage)) = held.and_then(|held| held.stage.map(|stage| (held, stage)))
            else {
                let update = self.store.update(&place, bytes(&entry), &found.version);
                if matches!(update.await?, ConditionalWrite::Written(_)) {
                    return Ok(Claimed::First);
                }
                continue;
            };
            if held.content != entry.content {
                return Ok(Claimed::Conflict);
            }
            return Ok(Claimed::Held(KeptKey {
                request_id: held.request_id,
                stage,
            }));
        }
        Err(StoreError::Unavailable)
    }

    async fn replaced(
        &self,
        key: &KeyOwner,
        holder: RequestId,
        next: impl FnOnce(Entry) -> Entry + Send,
    ) -> Result<bool, StoreError> {
        let place = self.place(key)?;
        let Some(found) = self.store.read(&place).await? else {
            return Ok(false);
        };
        let Some(held) = parse(&found.bytes).filter(|held| held.request_id == holder) else {
            return Ok(false);
        };
        let written = self
            .store
            .update(&place, bytes(&next(held)), &found.version);
        Ok(matches!(written.await?, ConditionalWrite::Written(_)))
    }

    /// What the object of `claim` holds once it took its key.
    fn entry(&self, claim: &KeyClaim<'_>) -> Entry {
        let parts = parts(claim.key);
        let content = [parts.as_slice(), &[claim.content]].concat();
        Entry {
            request_id: claim.request_id,
            content: self.digests.labelled("idempotency content", &content),
            stage: Some(KeyStage::InProgress),
            taken_at: claim.now,
        }
    }

    /// The key of the object of `key`.
    fn place(&self, key: &KeyOwner) -> Result<ObjectKey, StoreError> {
        let digest = self.digests.labelled("idempotency key", &parts(key));
        ObjectKey::new(&format!("{PREFIX}/{digest}")).ok_or(StoreError::Unavailable)
    }
}

impl<S: DatedWorkStore> WorkIdempotencyKeys<S> {
    /// Removes the keys that are past their time at `now` (REC-10.6, OPS-2.5).
    ///
    /// # Errors
    ///
    /// [`StoreError`] when the place does not answer.
    pub async fn remove_expired(&self, now: UtcTimestamp) -> Result<(), StoreError> {
        let prefix = ObjectKey::new(PREFIX).ok_or(StoreError::Unavailable)?;
        for entry in self.store.list_dated(&prefix).await? {
            if older(entry.written_at, now, KEPT) {
                self.store.delete(&entry.key).await?;
            }
        }
        Ok(())
    }
}

/// What identifies `key`.
fn parts(key: &KeyOwner) -> [&str; 3] {
    [
        key.owner.issuer_id.as_str(),
        key.owner.subject.as_str(),
        key.key.as_str(),
    ]
}

/// The content of the object that holds `entry`.
fn bytes(entry: &Entry) -> Vec<u8> {
    let stage = entry.stage.map(|stage| match stage {
        KeyStage::InProgress => "in_progress",
        KeyStage::Ended => "ended",
        KeyStage::Job => "job",
    });
    let content = json!({
        "request_id": entry.request_id.to_string(),
        "content": entry.content,
        "stage": stage,
        "taken_at": entry.taken_at.unix_nanoseconds().to_string(),
    });
    content.to_string().into_bytes()
}

/// What an object holds; `None` when it has another form.
fn parse(bytes: &[u8]) -> Option<Entry> {
    let content: Map<String, Value> = serde_json::from_slice(bytes).ok()?;
    let text = |name: &str| content.get(name).and_then(Value::as_str);
    Some(Entry {
        request_id: RequestId::parse(text("request_id")?).ok()?,
        content: text("content")?.to_owned(),
        stage: match text("stage") {
            Some("in_progress") => Some(KeyStage::InProgress),
            Some("ended") => Some(KeyStage::Ended),
            Some("job") => Some(KeyStage::Job),
            _ => None,
        },
        taken_at: UtcTimestamp::from_unix_nanoseconds(text("taken_at")?.parse().ok()?),
    })
}

impl<S: ObjectStore> IdempotencyKeys for WorkIdempotencyKeys<S> {
    fn claim<'a>(&'a self, claim: &'a KeyClaim<'a>) -> PortFuture<'a, Result<Claimed, StoreError>> {
        Box::pin(self.taken(claim))
    }

    fn take_over<'a>(
        &'a self,
        claim: &'a KeyClaim<'a>,
        holder: RequestId,
    ) -> PortFuture<'a, Result<bool, StoreError>> {
        let entry = self.entry(claim);
        Box::pin(self.replaced(claim.key, holder, |_| entry))
    }

    fn settle<'a>(
        &'a self,
        key: &'a KeyOwner,
        holder: RequestId,
        stage: Option<KeyStage>,
    ) -> PortFuture<'a, Result<(), StoreError>> {
        Box::pin(async move {
            let settled = self.replaced(key, holder, |held| Entry { stage, ..held });
            settled.await.map(|_| ())
        })
    }
}

#[cfg(test)]
mod tests;
