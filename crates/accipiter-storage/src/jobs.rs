//! The jobs in the work place, each object sealed with `jobs.encryption_key` (JOB-1.4a):
//!
//! - `jobs/state/<job_id>`: its state, written only if nobody changed it meanwhile (JOB-2.2a).
//! - `jobs/request/<job_id>`: what it asks, and for whom.
//! - `jobs/result/<job_id>/<run>/<number>`: the parts of the result of one of its runs.
//!
//! The names tell only the identifier of the job. What another key or another form sealed is
//! absent, and is removed once it is past its time.

mod format;
mod sealing;

use std::collections::BTreeSet;
use std::sync::Arc;

use accipiter_contracts::RequestId;
use accipiter_ports::{
    ConditionalWrite, DatedWorkStore, FoundJob, JobRecord, JobRequest, JobStore, ObjectEntry,
    ObjectKey, PortFuture, Randomness, StoreError, UtcTimestamp, Version,
};

pub use sealing::JobKey;
use sealing::JobObject;

/// The prefix of the keys of everything of the jobs.
const PREFIX: &str = "jobs";

/// The jobs kept in a work place.
pub struct WorkJobStore<S> {
    store: S,
    key: JobKey,
    randomness: Arc<dyn Randomness>,
}

impl<S: DatedWorkStore> WorkJobStore<S> {
    /// The jobs kept in `store`, the work place, sealed with `key` and nonces of `randomness`.
    pub fn new(store: S, key: JobKey, randomness: Arc<dyn Randomness>) -> Self {
        Self {
            store,
            key,
            randomness,
        }
    }

    fn sealed(
        &self,
        content: &[u8],
        job_id: RequestId,
        object: JobObject,
    ) -> Result<Vec<u8>, StoreError> {
        let mut nonce = [0; 12];
        self.randomness
            .fill(&mut nonce)
            .map_err(|_| StoreError::Unavailable)?;
        let sealed = self.key.seal(content, nonce, job_id, object);
        sealed.ok_or(StoreError::Unavailable)
    }

    /// Writes `content` as the `object` of `job_id`, which is not there yet.
    async fn put(
        &self,
        content: &[u8],
        job_id: RequestId,
        object: JobObject,
    ) -> Result<Version, StoreError> {
        let sealed = self.sealed(content, job_id, object)?;
        match self.store.create(&place(job_id, object)?, sealed).await? {
            ConditionalWrite::Written(version) => Ok(version),
            ConditionalWrite::Rejected => Err(StoreError::Unavailable),
        }
    }

    /// The content of the `object` of `job_id` and its version.
    async fn get(
        &self,
        job_id: RequestId,
        object: JobObject,
    ) -> Result<Option<(Vec<u8>, Version)>, StoreError> {
        let found = self.store.read(&place(job_id, object)?).await?;
        Ok(found.and_then(|found| {
            let content = self.key.open(found.bytes, job_id, object)?;
            Some((content, found.version))
        }))
    }

    async fn write_new(
        &self,
        record: &JobRecord,
        request: Option<&JobRequest>,
    ) -> Result<Version, StoreError> {
        let job_id = record.job_id;
        if let Some(request) = request {
            let content = format::request_bytes(request)?;
            self.put(&content, job_id, JobObject::Request).await?;
        }
        let state = format::record_bytes(record)?;
        let written = self.put(&state, job_id, JobObject::State).await;
        if written.is_err() {
            // The request of no job tells nobody anything; a pass removes it if this cannot.
            let _ = self.store.delete(&place(job_id, JobObject::Request)?).await;
        }
        written
    }

    async fn remove_runs(&self, job_id: RequestId, last: u32) -> Result<(), StoreError> {
        let parts = key(&format!("result/{job_id}"))?;
        for entry in self.store.list(Some(&parts)).await? {
            if run_of(&entry.key).is_none_or(|run| run <= last) {
                self.store.delete(&entry.key).await?;
            }
        }
        Ok(())
    }

    async fn remove_all(&self, job_id: RequestId) -> Result<(), StoreError> {
        self.remove_runs(job_id, u32::MAX).await?;
        for object in [JobObject::Request, JobObject::State] {
            self.store.delete(&place(job_id, object)?).await?;
        }
        Ok(())
    }

    async fn remove_unknown(
        &self,
        known: &BTreeSet<RequestId>,
        before: UtcTimestamp,
    ) -> Result<(), StoreError> {
        let prefix = ObjectKey::new(PREFIX).ok_or(StoreError::Unavailable)?;
        for entry in self.store.list_dated(&prefix).await? {
            let job = job_of(&entry.key);
            if entry.written_at < before && job.is_none_or(|job| !known.contains(&job)) {
                self.store.delete(&entry.key).await?;
            }
        }
        Ok(())
    }
}

/// The job whose object is at `key`.
fn job_of(key: &ObjectKey) -> Option<RequestId> {
    let name = key.as_str().split('/').nth(2)?;
    RequestId::parse(name).ok()
}

/// The run that stored the part at `key`.
fn run_of(key: &ObjectKey) -> Option<u32> {
    key.as_str().split('/').nth(3)?.parse().ok()
}

/// The key of the object `name` of the jobs.
fn key(name: &str) -> Result<ObjectKey, StoreError> {
    ObjectKey::new(&format!("{PREFIX}/{name}")).ok_or(StoreError::Unavailable)
}

/// Where the `object` of `job_id` is.
fn place(job_id: RequestId, object: JobObject) -> Result<ObjectKey, StoreError> {
    key(&match object {
        JobObject::Request => format!("request/{job_id}"),
        JobObject::State => format!("state/{job_id}"),
        JobObject::Part { run, number } => format!("result/{job_id}/{run}/{number:020}"),
    })
}

impl<S: DatedWorkStore> JobStore for WorkJobStore<S> {
    fn create<'a>(
        &'a self,
        record: &'a JobRecord,
        request: Option<&'a JobRequest>,
    ) -> PortFuture<'a, Result<Version, StoreError>> {
        Box::pin(self.write_new(record, request))
    }

    fn list(&self) -> PortFuture<'_, Result<Vec<RequestId>, StoreError>> {
        Box::pin(async move {
            let entries: Vec<ObjectEntry> = self.store.list(Some(&key("state")?)).await?;
            Ok(entries
                .iter()
                .filter_map(|entry| job_of(&entry.key))
                .collect())
        })
    }

    fn find(&self, job_id: RequestId) -> PortFuture<'_, Result<Option<FoundJob>, StoreError>> {
        Box::pin(async move {
            let found = self.get(job_id, JobObject::State).await?;
            Ok(found.and_then(|(content, version)| {
                let record = format::parse_record(&content, job_id)?;
                Some(FoundJob { record, version })
            }))
        })
    }

    fn request(&self, job_id: RequestId) -> PortFuture<'_, Result<Option<JobRequest>, StoreError>> {
        Box::pin(async move {
            let found = self.get(job_id, JobObject::Request).await?;
            Ok(found.and_then(|(content, _)| format::parse_request(&content)))
        })
    }

    fn update<'a>(
        &'a self,
        record: &'a JobRecord,
        expected: &'a Version,
    ) -> PortFuture<'a, Result<Option<Version>, StoreError>> {
        Box::pin(async move {
            let (job_id, object) = (record.job_id, JobObject::State);
            let sealed = self.sealed(&format::record_bytes(record)?, job_id, object)?;
            let place = place(job_id, object)?;
            match self.store.update(&place, sealed, expected).await? {
                ConditionalWrite::Written(version) => Ok(Some(version)),
                ConditionalWrite::Rejected => Ok(None),
            }
        })
    }

    fn write_part(
        &self,
        job_id: RequestId,
        run: u32,
        number: u64,
        part: Vec<u8>,
    ) -> PortFuture<'_, Result<(), StoreError>> {
        Box::pin(async move {
            let object = JobObject::Part { run, number };
            self.put(&part, job_id, object).await.map(|_| ())
        })
    }

    fn read_part(
        &self,
        job_id: RequestId,
        run: u32,
        number: u64,
    ) -> PortFuture<'_, Result<Option<Vec<u8>>, StoreError>> {
        Box::pin(async move {
            let found = self.get(job_id, JobObject::Part { run, number }).await?;
            Ok(found.map(|(part, _)| part))
        })
    }

    fn remove_result(&self, job_id: RequestId, run: u32) -> PortFuture<'_, Result<(), StoreError>> {
        Box::pin(self.remove_runs(job_id, run))
    }

    fn remove(&self, job_id: RequestId) -> PortFuture<'_, Result<(), StoreError>> {
        Box::pin(self.remove_all(job_id))
    }

    fn remove_strays<'a>(
        &'a self,
        known: &'a BTreeSet<RequestId>,
        before: UtcTimestamp,
    ) -> PortFuture<'a, Result<(), StoreError>> {
        Box::pin(self.remove_unknown(known, before))
    }
}

#[cfg(test)]
mod tests;
