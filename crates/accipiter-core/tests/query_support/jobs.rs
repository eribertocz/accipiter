//! A replica that offers jobs, and keeps idempotency keys, in the stores of the tests.

use std::sync::Arc;
use std::time::Duration;

use accipiter_contracts::documents::job::Job;
use accipiter_contracts::{RequestId, Timestamp};
use accipiter_core::{Collected, Collecting, JobCancellation, JobSettings};
use accipiter_ports::{
    AdoptedPublication, AdoptionEntry, AuditEvent, Identity, ListedPublication, ManifestId,
    PublicationState, Scope, Status, Subject, UtcTimestamp,
};

use super::job_stores::{MemoryJobs, MemoryKeys};
use super::{Harness, MANIFEST, READABLE_UNTIL, identity, publication, request};

/// `publication`, of [`MANIFEST`], as the list of adoptions gives it.
fn listed(publication: AdoptedPublication) -> ListedPublication {
    let entry = AdoptionEntry::new(
        ManifestId::new(MANIFEST).unwrap(),
        UtcTimestamp::from_unix_nanoseconds(0),
        Timestamp::try_from("2027-01-15T06:00:00Z".to_owned()).unwrap(),
    );
    let until = UtcTimestamp::from_unix_nanoseconds(READABLE_UNTIL);
    ListedPublication::new(entry, publication, until, true)
}

/// A replica with `settings` over `store`, which takes the jobs of the queue.
pub fn replica(store: &Arc<MemoryJobs>, settings: &JobSettings) -> Harness {
    let harness = Harness::new().with_jobs(store, settings);
    harness.start_jobs();
    harness
}

/// A replica over a store of its own, which takes no job until [`Harness::start_jobs`].
pub fn idle(settings: &JobSettings) -> (Harness, Arc<MemoryJobs>) {
    let store = Arc::new(MemoryJobs::default());
    (Harness::new().with_jobs(&store, settings), store)
}

/// The user `subject`, who may use the jobs.
pub fn someone(subject: &str) -> Identity {
    Identity {
        subject: Subject::new(subject.to_owned()).unwrap(),
        ..Harness::background()
    }
}

/// What `caller` reads of `job_id`, or the code that refused it.
pub fn status(harness: &Harness, caller: &Identity, job_id: RequestId) -> Result<Job, String> {
    waited(harness, caller, job_id, None)
}

/// As [`status`], with the answer waiting for another state.
pub fn waited(
    harness: &Harness,
    caller: &Identity,
    job_id: RequestId,
    wait: Option<Duration>,
) -> Result<Job, String> {
    let (received, requested) = (harness.receive(), job_id.to_string());
    let read = harness.path.job_status(&received, caller, &requested, wait);
    let read = harness.runtime.block_on(read);
    read.map_err(|error| error.code.as_str().to_owned())
}

/// Cancels `job_id` as its creator.
pub fn cancel(harness: &Harness, job_id: RequestId) -> JobCancellation {
    let (received, caller, job_id) = (harness.receive(), Harness::background(), job_id.to_string());
    let cancelled = harness.path.cancel_job(&received, &caller, &job_id);
    harness.runtime.block_on(cancelled).unwrap()
}

/// The status of every end record of `job_id`.
pub fn ends(harness: &Harness, job_id: RequestId) -> Vec<Status> {
    let events = harness.audit.events();
    let ends = events.iter().filter_map(|event| match event {
        AuditEvent::RequestEnd(end) if end.context.request_id == job_id => Some(end.status.clone()),
        _ => None,
    });
    ends.collect()
}

impl Harness {
    /// The harness, which offers jobs kept in `store` with `settings`.
    pub fn with_jobs(self, store: &Arc<MemoryJobs>, settings: &JobSettings) -> Self {
        let model = ("a".repeat(64), b"model".to_vec());
        let versions = &self.regeneration.versions.0;
        versions.lock().unwrap().insert(model.0, model.1);
        let adoptions = &self.regeneration.adoptions.0;
        let publication = match &*self.publication.state.lock().unwrap() {
            PublicationState::Adopted(publication) => publication.clone(),
            PublicationState::None => publication(),
        };
        adoptions.lock().unwrap().push(listed(publication));
        let store = Arc::clone(store);
        self.rewired(|path| path.with_jobs(store, *settings))
    }

    /// The harness, which keeps its idempotency keys in `keys`.
    pub fn with_keys(self, keys: &Arc<MemoryKeys>) -> Self {
        let keys = Arc::clone(keys);
        self.rewired(|path| path.with_idempotency(keys))
    }

    /// Takes the jobs of the queue from now on.
    pub fn start_jobs(&self) {
        let _entered = self.runtime.enter();
        self.path.start_jobs();
    }

    /// Lets the tasks of the replica go on for `time`.
    pub fn pause(&self, time: Duration) {
        self.runtime
            .block_on(async { tokio::time::sleep(time).await });
    }

    /// The job that `caller` creates with `body`.
    pub fn create_as(&self, caller: &Identity, body: &str) -> Job {
        self.try_create(caller, body).unwrap()
    }

    /// As [`Harness::create_as`], or the code that refused it.
    pub fn try_create(&self, caller: &Identity, body: &str) -> Result<Job, String> {
        let (received, body) = (self.receive(), request(body));
        let created = self.path.create_job(&received, caller, &body);
        let created = self.runtime.block_on(created);
        created.map_err(|error| error.code.as_str().to_owned())
    }

    /// The job that [`Harness::background`] creates with `body`.
    pub fn create(&self, body: &str) -> RequestId {
        let job = self.create_as(&Self::background(), body);
        RequestId::parse(job.job_id.as_str()).unwrap()
    }

    /// [`identity`], which may use the jobs.
    pub fn background() -> Identity {
        Identity {
            scopes: [Scope::Query, Scope::Background].into(),
            ..identity()
        }
    }

    /// What `caller` collects of `job_id`: the items of its answer, or the code that refused it.
    pub fn collect_as(
        &self,
        caller: &Identity,
        job_id: RequestId,
    ) -> Result<Vec<accipiter_core::ResultItem>, String> {
        let collected = self.collect_of(caller, job_id, Collecting::Job);
        collected.map(|(_, items)| items)
    }

    /// As [`Harness::collect_as`], what `collecting` takes of it, and what that is.
    pub fn collect_of(
        &self,
        caller: &Identity,
        job_id: RequestId,
        collecting: Collecting,
    ) -> Result<(Collected, Vec<accipiter_core::ResultItem>), String> {
        let received = self.receive();
        let job_id = job_id.to_string();
        self.runtime.block_on(async {
            let stream = self
                .path
                .collect(&received, caller, (&job_id, collecting), |_| true)
                .await;
            let (collected, stream) = stream.map_err(|error| error.code.as_str().to_owned())?;
            Ok((collected, super::drain(stream).await))
        })
    }
}
