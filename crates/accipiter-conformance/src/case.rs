//! A conformance case once it meets the case format (CFS-3).

use crate::version::Version;

/// A case that meets the case format.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Case {
    /// The identifier, equal to the file name without `.toml`.
    pub id: String,
    /// Every rule the case covers, in the order the case lists them.
    pub rules: Vec<String>,
    /// The first version in which the case must pass.
    pub since: Version,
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
}

/// One step of a case (CFS-3.2).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Step {
    /// A call of a function of the core, which the runner translates to each door.
    Call(String),
    /// An action of the test environment.
    Action(Action),
}

/// The closed list of environment actions (CFS-3.2).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Action {
    /// `publish_manifest`.
    PublishManifest,
    /// `withdraw_manifest`.
    WithdrawManifest,
    /// `advance_clock`.
    AdvanceClock,
    /// `activate_model`.
    ActivateModel,
    /// `stop_service`.
    StopService,
    /// `start_service`.
    StartService,
    /// `kill_worker`.
    KillWorker,
    /// `alter_object`.
    AlterObject,
}

impl Action {
    /// The action a case names with `name`, if it is on the closed list.
    #[must_use]
    pub fn from_name(name: &str) -> Option<Self> {
        match name {
            "publish_manifest" => Some(Self::PublishManifest),
            "withdraw_manifest" => Some(Self::WithdrawManifest),
            "advance_clock" => Some(Self::AdvanceClock),
            "activate_model" => Some(Self::ActivateModel),
            "stop_service" => Some(Self::StopService),
            "start_service" => Some(Self::StartService),
            "kill_worker" => Some(Self::KillWorker),
            "alter_object" => Some(Self::AlterObject),
            _ => None,
        }
    }
}
