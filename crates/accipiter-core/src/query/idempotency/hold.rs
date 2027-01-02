//! What the first request with a key holds until it ends: the others of this replica learn from it
//! what it pinned and what became of it, and the store what its key stands for (REC-10.3a).

use std::sync::Arc;

use accipiter_contracts::RequestId;
use accipiter_contracts::documents::job::Job;
use accipiter_ports::{KeyOwner, KeyStage, RequestOutcome};
use tokio::sync::watch;

use super::super::pinning::Pin;
use super::{Entry, Idempotency};

/// Where the first request is.
#[derive(Clone)]
pub(in crate::query) enum Phase {
    /// It did not pin anything yet.
    Preparing,
    /// It runs over this.
    Pinned(Box<Pin>),
    /// It became this job.
    Job(Box<Job>),
    /// It ended.
    Ended,
}

/// The key that a request holds. Once it is dropped nobody of this replica joins the request, and
/// the key is free unless its end was told.
#[derive(Default)]
pub(in crate::query) struct Hold(Option<Held>);

struct Held {
    idempotency: Arc<Idempotency>,
    key: KeyOwner,
    entry: Arc<Entry>,
    request_id: RequestId,
    /// Whether the store says that the request has the key.
    is_taken: bool,
}

/// The name of `key` among those of a replica.
fn name(key: &KeyOwner) -> (String, String, String) {
    (
        key.owner.issuer_id.as_str().to_owned(),
        key.owner.subject.as_str().to_owned(),
        key.key.as_str().to_owned(),
    )
}

/// What the execution of the requests of `key` is found by. It never leaves the memory of the
/// replica, and no `cache_key.key` has its form.
fn shared_as(key: &KeyOwner) -> String {
    let (issuer_id, subject, key) = name(key);
    serde_json::json!([issuer_id, subject, key]).to_string()
}

impl Idempotency {
    /// Registers the request `request_id` as the first of this replica with `key`, or gives the
    /// one that is.
    pub(super) fn enter(
        self: &Arc<Self>,
        key: &KeyOwner,
        content: &str,
        request_id: RequestId,
    ) -> Result<Hold, Arc<Entry>> {
        let mut here = self.here();
        if let Some(entry) = here.get(&name(key)) {
            return Err(Arc::clone(entry));
        }
        let entry = Arc::new(Entry {
            content: content.to_owned(),
            shared_as: shared_as(key),
            phase: watch::Sender::new(Phase::Preparing),
        });
        here.insert(name(key), Arc::clone(&entry));
        Ok(Hold(Some(Held {
            idempotency: Arc::clone(self),
            key: key.clone(),
            entry,
            request_id,
            is_taken: false,
        })))
    }
}

impl Hold {
    /// The same, once the store says that the request has the key.
    pub(super) fn taken(mut self) -> Self {
        if let Some(held) = &mut self.0 {
            held.is_taken = true;
        }
        self
    }

    /// What those that come after learn from it, when it holds a key.
    pub(in crate::query) fn entry(&self) -> Option<Arc<Entry>> {
        self.0.as_ref().map(|held| Arc::clone(&held.entry))
    }

    /// Tells that the request became `job`.
    pub(in crate::query) async fn became(mut self, job: &Job) {
        if let Some(held) = self.0.take() {
            let keys = Arc::clone(&held.idempotency.keys);
            // The others learn it from the store if this replica cannot tell it.
            let _ = keys
                .settle(&held.key, held.request_id, Some(KeyStage::Job))
                .await;
            held.leave(Phase::Job(Box::new(job.clone())));
        }
    }

    /// Tells that the request ended with `outcome`: one without a result frees its key.
    pub(in crate::query) async fn ended(mut self, outcome: &RequestOutcome) {
        if let Some(held) = self.0.take() {
            let stage = matches!(outcome, RequestOutcome::Succeeded).then_some(KeyStage::Ended);
            let keys = Arc::clone(&held.idempotency.keys);
            let _ = keys.settle(&held.key, held.request_id, stage).await;
            held.leave(Phase::Ended);
        }
    }
}

impl Held {
    /// Lets nobody else join the request, which those that did see at `phase`.
    fn leave(&self, phase: Phase) {
        self.idempotency.here().remove(&name(&self.key));
        self.entry.phase.send_replace(phase);
    }
}

impl Drop for Hold {
    fn drop(&mut self) {
        let Some(held) = self.0.take() else {
            return;
        };
        held.leave(Phase::Ended);
        if let (true, Ok(runtime)) = (held.is_taken, tokio::runtime::Handle::try_current()) {
            runtime.spawn(async move {
                let keys = Arc::clone(&held.idempotency.keys);
                let _ = keys.settle(&held.key, held.request_id, None).await;
            });
        }
    }
}
