//! `accipiter.job`: the state of a job (`spec/contracts/job.md`).

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

use crate::presence::present;
use crate::read::Contract;
use crate::text::{Timestamp, Uuid};
use crate::version::{ContractVersion, contract_name};

contract_name!(JobContract, "accipiter.job");

/// An `accipiter.job` document. The schema allows additional properties: they are kept in
/// [`Job::additional`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Job {
    /// `contract`.
    pub contract: JobContract,
    /// `contract_version`.
    pub contract_version: ContractVersion<1>,
    /// `job_id`: the `request_id` of the job.
    pub job_id: Uuid,
    /// `kind`.
    pub kind: JobKind,
    /// `state` (JOB-2.1).
    pub state: JobState,
    /// `created_at`.
    pub created_at: Timestamp,
    /// `started_at`.
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    pub started_at: Option<Timestamp>,
    /// `finished_at`.
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    pub finished_at: Option<Timestamp>,
    /// `queue_position`.
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    pub queue_position: Option<u64>,
    /// `progress` (EXD-7.1).
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    pub progress: Option<Map<String, Value>>,
    /// `result_expires_at` (JOB-3.4).
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    pub result_expires_at: Option<Timestamp>,
    /// `error`: an object; the schema does not constrain it further.
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    pub error: Option<Map<String, Value>>,
    /// Properties the schema does not name.
    #[serde(flatten)]
    pub additional: Map<String, Value>,
}

/// The kind of a job.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum JobKind {
    /// `query`.
    Query,
    /// `export`.
    Export,
    /// `pages`.
    Pages,
    /// `rehearsal`.
    Rehearsal,
}

/// The state of a job (JOB-2.1).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum JobState {
    /// `queued`.
    Queued,
    /// `running`.
    Running,
    /// `succeeded`.
    Succeeded,
    /// `failed`.
    Failed,
    /// `cancelled`.
    Cancelled,
    /// `expired`.
    Expired,
}

impl Contract for Job {
    const NAME: &'static str = JobContract::TEXT;
    const VERSION: &'static str = "1.0.0";
    const MAJOR_VERSION: u64 = 1;
}
