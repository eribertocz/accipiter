//! What the replica keeps of its requests in the work place: the jobs with their results, as
//! `[jobs]` declares them (JOB-1.4, JOB-1.6), the statuses of the requests (API-6.4) and the
//! idempotency keys (REC-10.3b); and the pass that removes the last two when their time ends.

use std::sync::Arc;
use std::time::Duration;

use accipiter_core::{Clock, JobSettings, QueryPath, SystemRandomness};
use accipiter_ports::{JobStore, RequestStatuses};
use accipiter_storage::OwnerDigestKey;
use accipiter_storage::idempotency::WorkIdempotencyKeys;
use accipiter_storage::jobs::{JobKey, WorkJobStore};
use accipiter_storage::places::{PlaceLocation, WorkPlace};
use accipiter_storage::requests::WorkRequestStatuses;
use accipiter_storage::secrets::SecretReader;

use super::ServeFailure;
use super::data::DataInputs;
use super::keys::{JOBS_ENCRYPTION_KEY, ReadKeys};
use super::secrets::failure;
use crate::configuration::{JobsConfiguration, StartupSettings};

/// How often what is past its time is removed.
const PASS_INTERVAL: Duration = Duration::from_mins(1);

/// What a replica keeps of its requests in the work place.
pub struct Kept {
    requests: KeptRequests,
    /// How long the status of a request is kept (API-6.4).
    status_retention: Duration,
    /// The jobs, when the installation has them (JOB-1.6).
    pub(super) jobs: Option<KeptJobs>,
}

impl Kept {
    /// What `inputs` keep, whose owners are digests of `owner_key`, and from now on, at the time of
    /// `clock`, without what is past its time.
    ///
    /// # Errors
    ///
    /// As [`KeptJobs::of`].
    pub(super) fn start(
        inputs: &DataInputs<'_>,
        owner_key: &OwnerDigestKey,
        keys: &mut ReadKeys,
        clock: &Arc<dyn Clock>,
    ) -> Result<Self, ServeFailure> {
        let work = inputs.places.work();
        let configuration = &inputs.kept;
        let place = (work, inputs.startup);
        let jobs = KeptJobs::of(configuration.jobs.as_ref(), place, inputs.secrets, keys)?;
        let requests = KeptRequests::new(work, owner_key);
        requests.remove_expired(clock, configuration.status_retention);
        Ok(Self {
            requests,
            status_retention: configuration.status_retention,
            jobs,
        })
    }

    /// The statuses of the requests.
    pub(super) fn statuses(&self) -> Arc<dyn RequestStatuses> {
        Arc::clone(&self.requests.statuses) as _
    }

    /// `path`, which keeps its requests here.
    pub(super) fn serve(self, path: QueryPath) -> QueryPath {
        let path = path
            .with_idempotency(self.requests.keys)
            .with_status_retention(self.status_retention);
        match self.jobs {
            Some(jobs) => path.with_jobs(jobs.store, jobs.settings),
            None => path,
        }
    }
}

/// The statuses and the idempotency keys of the requests, in the work place.
struct KeptRequests {
    /// The statuses of the requests.
    statuses: Arc<WorkRequestStatuses<&'static WorkPlace>>,
    /// The idempotency keys.
    keys: Arc<WorkIdempotencyKeys<&'static WorkPlace>>,
}

impl KeptRequests {
    /// Those of `work`, whose owners are digests of `owner_key` (OPS-2.14).
    fn new(work: &'static WorkPlace, owner_key: &OwnerDigestKey) -> Self {
        Self {
            statuses: Arc::new(WorkRequestStatuses::new(work, owner_key.clone())),
            keys: Arc::new(WorkIdempotencyKeys::new(work, owner_key.clone())),
        }
    }

    /// Removes from now on, in the background until the runtime stops, each status `retention`
    /// after its request ended, and each key past its time, at the time of `clock`. What a pass
    /// cannot remove stays for the next one.
    fn remove_expired(&self, clock: &Arc<dyn Clock>, retention: Duration) {
        let (statuses, keys) = (Arc::clone(&self.statuses), Arc::clone(&self.keys));
        let clock = Arc::clone(clock);
        drop(tokio::spawn(async move {
            loop {
                let now = clock.now_utc();
                let _ = statuses.remove_expired(now, retention).await;
                let _ = keys.remove_expired(now).await;
                tokio::time::sleep(PASS_INTERVAL).await;
            }
        }));
    }
}

/// The jobs of an installation that has them, and where they are kept.
pub(super) struct KeptJobs {
    pub(super) store: Arc<dyn JobStore>,
    pub(super) settings: JobSettings,
}

impl KeptJobs {
    /// The jobs of `configuration` in `work`, the place that `startup` declares, once their key is
    /// an encryption key unlike every other read before (JOB-1.4a, OPS-4.3a); `None` without
    /// `[jobs]`.
    ///
    /// # Errors
    ///
    /// [`ServeFailure`] when the key cannot be read or is a key read before.
    fn of(
        configuration: Option<&JobsConfiguration>,
        (work, startup): (&'static WorkPlace, &StartupSettings),
        secrets: &SecretReader,
        keys: &mut ReadKeys,
    ) -> Result<Option<Self>, ServeFailure> {
        let Some(configuration) = configuration else {
            return Ok(None);
        };
        let key = secrets
            .encryption_key(&configuration.key)
            .map_err(|error| failure(&error))?;
        keys.encryption(JOBS_ENCRYPTION_KEY, key.fingerprint())?;
        let key = JobKey::new(key.as_bytes()).ok_or(ServeFailure::SecretInvalid)?;
        let randomness = Arc::new(SystemRandomness::new());
        Ok(Some(Self {
            store: Arc::new(WorkJobStore::new(work, key, randomness)),
            settings: JobSettings {
                one_replica: is_local(&startup.storage.work.location),
                ..configuration.settings
            },
        }))
    }
}

/// Whether the work place at `location` belongs to this replica alone (OPS-2.9).
const fn is_local(location: &PlaceLocation) -> bool {
    matches!(location, PlaceLocation::Local { .. })
}
