//! A conformance case once it meets the case format (CFS-3).

use std::collections::BTreeMap;

use serde_json::{Map, Value};

use crate::functions::Function;
use crate::version::Version;

/// A case that meets the case format.
#[derive(Debug, Clone, PartialEq)]
pub struct Case {
    /// The identifier, equal to the file name without `.toml`.
    pub id: String,
    /// Every rule the case covers, in the order the case lists them.
    pub rules: Vec<String>,
    /// The first version in which the case must pass.
    pub since: Version,
    /// The configuration, `default` when the case names none.
    pub config: String,
    /// The Menura model that is active when the case starts, if any.
    pub model: Option<String>,
    /// The data that Mergus published when the case starts, if any.
    pub data: Option<String>,
    /// The injected clock at the start, in nanoseconds since the Unix epoch (CFS-3.11).
    pub clock: i128,
    /// The doors the case runs through.
    pub doors: Doors,
    /// The steps, in order.
    pub steps: Vec<Step>,
}

/// The doors a case runs through (CFS-3.8).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Doors {
    /// Every door that exists in the version.
    All,
    /// The doors listed.
    Listed(Vec<Door>),
}

impl Doors {
    /// The doors that a case runs through, where `All` is every door that exists.
    #[must_use]
    pub fn listed(&self) -> Vec<Door> {
        match self {
            Self::All => Door::EXISTING.to_vec(),
            Self::Listed(doors) => doors.clone(),
        }
    }
}

/// One door of Accipiter.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Door {
    /// The HTTP API.
    Api,
    /// The MCP door.
    Mcp,
    /// The SQL door (Arrow Flight SQL).
    Sql,
}

impl Door {
    /// The doors that exist in this version. The SQL door enters in 0.14.0.
    pub const EXISTING: [Self; 2] = [Self::Api, Self::Mcp];

    /// The door a case names with `name`, if any.
    #[must_use]
    pub fn from_name(name: &str) -> Option<Self> {
        match name {
            "api" => Some(Self::Api),
            "mcp" => Some(Self::Mcp),
            "sql" => Some(Self::Sql),
            _ => None,
        }
    }

    /// The name that a case gives it.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Api => "api",
            Self::Mcp => "mcp",
            Self::Sql => "sql",
        }
    }
}

/// One step of a case (CFS-3.2).
#[derive(Debug, Clone, PartialEq)]
pub struct Step {
    /// Its `id`, or `steps[<index>]` when it gives none.
    pub id: String,
    /// What it does.
    pub work: Work,
}

/// What a step does.
#[derive(Debug, Clone, PartialEq)]
pub enum Work {
    /// A call of a function of the core, which the runner translates to each door.
    Call(Box<Call>),
    /// An action of the test environment.
    Action(Action),
}

/// A call of a function.
#[derive(Debug, Clone, PartialEq)]
pub struct Call {
    /// The function.
    pub function: &'static Function,
    /// The identity that asks, by the name of its file; without one, no token is sent.
    pub identity: Option<String>,
    /// The arguments, `session` among them.
    pub arguments: Map<String, Value>,
    /// What is expected of the answer.
    pub expect: Expect,
}

/// The actions of the test environment, the closed list of CFS-3.2.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Action {
    /// `publish_manifest`: the pointer of Mergus names `manifest`, and the replica adopted it.
    PublishManifest {
        /// The identifier of the manifest.
        manifest: String,
    },
    /// `withdraw_manifest`: Mergus marks `manifest` as withdrawn, and the replica read it.
    WithdrawManifest {
        /// The identifier of the manifest.
        manifest: String,
    },
    /// `advance_clock`.
    AdvanceClock {
        /// How far the clock moves, in seconds.
        seconds: u32,
    },
    /// `activate_model`: registered, proposed and activated, as an administrator does.
    ActivateModel {
        /// The model, by the name of its directory.
        model: String,
    },
    /// `stop_service`.
    StopService(Service),
    /// `start_service`.
    StartService(Service),
    /// `kill_worker`: every worker process of the replica ends at once.
    KillWorker,
    /// `alter_object`: in every object of the place `place` whose path starts with `under` and
    /// that holds the text `from`, that text becomes `to`.
    AlterObject {
        /// The place of the replica: `durable`, `seals` or `work`.
        place: String,
        /// The start of the path of the objects in the place.
        under: String,
        /// The text to replace.
        from: String,
        /// The text that takes its place.
        to: String,
    },
}

/// A test service of a run that a case can stop and start (CFS-6.1).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Service {
    /// `identity_provider`: the issuers of the identities of the case.
    IdentityProvider,
}

/// What a step expects of the answer (CFS-3.3 to CFS-3.9).
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Expect {
    /// `status`, `ok` when the step does not say: the exact error code otherwise.
    pub status: Status,
    /// `rows`, with `order` and `tolerance`.
    pub rows: Option<Rows>,
    /// `fingerprint`: that of the result.
    pub fingerprint: Option<Value>,
    /// `document`: the whole document of the answer.
    pub document: Option<Value>,
    /// `audit`.
    pub audit: Option<Audit>,
    /// `absent`: the texts that appear in nothing the step produced.
    pub absent: Vec<String>,
    /// `identical_to`: the step whose answer is the same, apart from the `request_id`.
    pub identical_to: Option<String>,
    /// `save`: the path of each value kept, by the name of its variable.
    pub save: BTreeMap<String, String>,
}

/// The status a step expects.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub enum Status {
    /// An answer without an error.
    #[default]
    Ok,
    /// An error with this exact code.
    Error {
        /// The code.
        code: String,
        /// What the registry states of it; `None` for a code of Menura, whose class the runner
        /// reads from the answer.
        registered: Option<Registered>,
    },
}

/// What the registry of error codes states of one code.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Registered {
    /// The class.
    pub class: String,
    /// The HTTP status of its table, when it is not that of its class.
    pub http_status: Option<u16>,
}

/// The rows a step expects, read from the CSV file next to the case (CFS-3.4).
#[derive(Debug, Clone, PartialEq)]
pub struct Rows {
    /// The names of the columns, the first record of the file.
    pub columns: Vec<String>,
    /// The cells of each row; `None` is NULL, an empty field without quotes.
    pub rows: Vec<Vec<Option<String>>>,
    /// Whether the order of the rows counts.
    pub is_exact: bool,
    /// The greatest difference between two floats taken as equal.
    pub tolerance: f64,
}

/// The audit records a step expects (CFS-3.6).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Audit {
    /// How many records the request of the step left.
    pub records: u64,
    /// The purpose of each of them.
    pub purpose: Option<String>,
    /// The outcome of the last one: its error code, or its status when it has none.
    pub outcome: Option<String>,
}
