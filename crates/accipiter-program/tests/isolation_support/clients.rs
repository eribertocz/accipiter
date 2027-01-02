//! What the clients of a replica of the tests may take of it, and its spools on disk (LIM-7,
//! LIM-10).

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use accipiter_core::{ClientLimits, JobSettings, QueryPath};
use accipiter_ports::SystemRandomness;
use accipiter_storage::PlatformDirectoryCheck;
use accipiter_storage::jobs::{JobKey, WorkJobStore};
use accipiter_storage::places::Places;
use accipiter_storage::spool::LocalSpools;

/// The `storage.local_temp` of a replica, in its directory.
const SPOOLS: &str = "local_temp";

/// What the clients of a replica may take of it (LIM-7, LIM-10).
#[derive(Clone, Copy)]
pub struct Clients {
    pub limits: ClientLimits,
    /// The most the spools take together, `storage.local_temp.max_bytes`.
    pub spool_bytes: u64,
    /// The port of a web page of this machine, whose origin the MCP door admits (MCP-2.5).
    pub web_page: Option<u16>,
    /// What `[jobs]` says, when the replica has it (JOB-1.6).
    pub jobs: Option<&'static JobSettings>,
}

impl Default for Clients {
    fn default() -> Self {
        Self {
            limits: ClientLimits::default(),
            spool_bytes: 1 << 30,
            web_page: None,
            jobs: None,
        }
    }
}

impl Clients {
    /// `path` with these limits, its spools under the replica directory `root`, and its jobs in the
    /// work place of `places`.
    pub(super) fn limit(self, path: QueryPath, root: &Path, places: &'static Places) -> QueryPath {
        let spools = LocalSpools::prepare(
            &root.join(SPOOLS),
            std::process::id(),
            self.spool_bytes,
            Arc::new(SystemRandomness::new()),
            &PlatformDirectoryCheck,
        );
        let path = path
            .with_spools(Arc::new(spools.unwrap()))
            .with_client_limits(self.limits);
        let Some(jobs) = self.jobs else {
            return path;
        };
        let key = JobKey::new(&[0x6a; 32]).unwrap();
        let store = WorkJobStore::new(places.work(), key, Arc::new(SystemRandomness::new()));
        path.with_jobs(Arc::new(store), *jobs)
    }
}

/// The files of the spools of the replica in the directory `root`, without the lock of their
/// directory (LIM-7.2a).
pub(super) fn spools(root: &Path) -> Vec<PathBuf> {
    let process = std::process::id().to_string();
    let directory = root.join(SPOOLS).join("spool").join(process);
    let entries = fs::read_dir(directory).unwrap();
    let files = entries.map(|entry| entry.unwrap().path());
    files.filter(|path| !path.ends_with("held")).collect()
}
