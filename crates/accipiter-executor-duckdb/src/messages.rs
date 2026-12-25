//! What the main process and a worker process say to each other (EXD-1.3, EXD-1.4).
//!
//! A worker process receives only what EXD-1.3 lists: the preparation of its engine once, then,
//! per query, the SQL of the plan, its typed parameters, the effective limits and the data
//! publication it must read. No message has a field for the token, the identity, the security
//! context or the original request, and every message refuses unknown fields.

use accipiter_ports::ExecutionLimits;
use serde::{Deserialize, Serialize};

use crate::plan::PlanParameter;
use crate::preparation::Preparation;
use crate::publication::PublicationSources;

/// A message from the main process to a worker process.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "snake_case")]
pub enum Order {
    /// Prepare the engine; sent once, first (EXD-2.2, EXD-3).
    Start(StartOrder),
    /// Execute one query (EXD-1.2).
    Query(WorkerQuery),
    /// Interrupt the query being executed, if any (EXD-6.3).
    Cancel,
    /// Read the time-zone names of the engine (SES-3.3, EXD-2.5): one fixed request, which
    /// carries no SQL.
    TimeZoneNames,
}

/// The first message to a worker process: the engine version the main process expects and the
/// preparation of the engine.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct StartOrder {
    /// The engine version the main process was built with (EXD-2.2).
    pub expected_engine_version: String,
    /// The preparation of the engine (EXD-3).
    pub preparation: Preparation,
}

/// One query: exactly what EXD-1.3 lets a worker process receive.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct WorkerQuery {
    /// The SQL of the plan, as Menura delivered it (REC-1.3).
    pub sql: String,
    /// The typed parameters of the plan, as Menura delivered them (REC-1.3).
    pub parameters: Vec<PlanParameter>,
    /// The effective limits of the execution (LIM-1.1).
    pub limits: EffectiveLimits,
    /// The data publication the query reads, and the databases attached for it (EXD-4).
    pub publication: PublicationSources,
}

/// The effective limits of one execution (LIM-1.1): timeout, rows, bytes and memory.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct EffectiveLimits {
    /// The timeout, in milliseconds.
    pub timeout_ms: u64,
    /// The maximum number of rows of the result.
    pub max_rows: u64,
    /// The maximum size of the result, in bytes.
    pub max_result_bytes: u64,
    /// The memory cap, in bytes.
    pub memory_bytes: u64,
}

impl From<&ExecutionLimits> for EffectiveLimits {
    fn from(limits: &ExecutionLimits) -> Self {
        Self {
            timeout_ms: u64::try_from(limits.timeout().as_millis()).unwrap_or(u64::MAX),
            max_rows: limits.max_rows(),
            max_result_bytes: limits.max_result_bytes().bytes(),
            memory_bytes: limits.worker_memory().bytes(),
        }
    }
}

/// A message from a worker process to the main process. The rows of a result are not
/// messages: they travel as Arrow batches (EXD-1.4).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "snake_case")]
pub enum Report {
    /// The engine is prepared and of the expected version.
    Started(Started),
    /// The engine could not be started (EXD-2.2, EXD-3).
    Refused(StartRefusal),
    /// Every batch of the result was sent.
    Finished,
    /// The query failed; no further batch follows.
    Failed(QueryFailure),
    /// The time-zone names of the engine, in byte order (SES-3.3).
    TimeZoneNames(Vec<String>),
}

/// The answer to [`StartOrder`] of a worker process that is ready.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Started {
    /// The identifier the system gives the process.
    pub process_id: u32,
    /// The version of its engine.
    pub engine_version: String,
}

/// Why a worker process did not start.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StartRefusal {
    /// Its engine is not the expected version (EXD-2.2), or an extension embedded in the binary
    /// does not have its pinned SHA-256 (EXD-2.4).
    EngineVersion,
    /// The engine could not be opened or prepared (EXD-3).
    Preparation,
}

/// Why a query failed inside a worker process.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum QueryFailure {
    /// A parameter cannot be converted (EXD-5.3).
    ParameterType,
    /// The SQL is not a single read query (EXD-5.7).
    NotAQuery,
    /// A source cannot be read (EXD-6.7, EXD-4.13): the one of this database name, when it is
    /// known (LIM-9.1a).
    SourceUnavailable(Option<String>),
    /// A source is not of the type the manifest declares (EXD-4.10).
    SourceEngineMismatch,
    /// The store answered that the pinned catalog version, or one of its files, does not
    /// exist (EXD-4.7).
    VersionExpired,
    /// The query exceeded the memory cap and the temporary disk (EXD-6.4); `healthy` tells
    /// whether the engine still answers.
    ResourcesExceeded {
        /// Whether the engine still answers a query.
        healthy: bool,
    },
    /// The query was interrupted on request (EXD-6.3).
    Interrupted,
    /// The SQL raised a runtime code of Menura (EXD-6.5, Menura EXE-5.3).
    Runtime(String),
    /// Any other error of the engine, with its original message, which goes only to the
    /// restricted technical log (EXD-6.5, EXD-6.6).
    Engine(String),
}

impl QueryFailure {
    /// The failure, naming `database` as the source that cannot be read, if that is the reason.
    #[must_use]
    pub fn of_source(self, database: Option<&str>) -> Self {
        match self {
            Self::SourceUnavailable(None) => Self::SourceUnavailable(database.map(str::to_owned)),
            other => other,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn query() -> WorkerQuery {
        WorkerQuery {
            sql: "SELECT 1".to_owned(),
            parameters: vec![PlanParameter {
                position: 1,
                logical_type: crate::logical_type::LogicalType::Text,
                value: serde_json::json!("x"),
            }],
            limits: EffectiveLimits {
                timeout_ms: 30_000,
                max_rows: 1_000_000,
                max_result_bytes: 512 << 20,
                memory_bytes: 4 << 30,
            },
            publication: PublicationSources {
                publication: "publication-7".to_owned(),
                databases: Vec::new(),
                catalogs: Vec::new(),
                default_database: None,
            },
        }
    }

    #[test]
    fn exd_1_3_a_query_carries_only_sql_parameters_limits_and_publication() {
        let order = serde_json::to_value(Order::Query(query())).unwrap();
        let fields: Vec<&String> = order["query"].as_object().unwrap().keys().collect();
        assert_eq!(fields, ["limits", "parameters", "publication", "sql"]);
        let limits: Vec<&String> = order["query"]["limits"]
            .as_object()
            .unwrap()
            .keys()
            .collect();
        assert_eq!(
            limits,
            ["max_result_bytes", "max_rows", "memory_bytes", "timeout_ms"]
        );
    }

    #[test]
    fn exd_1_3_a_query_with_a_token_or_an_identity_is_refused() {
        for field in ["token", "identity", "security_context", "request"] {
            let mut order = serde_json::to_value(Order::Query(query())).unwrap();
            order["query"][field] = serde_json::json!("invented");
            assert!(serde_json::from_value::<Order>(order).is_err(), "{field}");
        }
    }

    #[test]
    fn exd_1_3_a_query_survives_the_channel() {
        let order = Order::Query(query());
        let text = serde_json::to_vec(&order).unwrap();
        assert_eq!(serde_json::from_slice::<Order>(&text).unwrap(), order);
    }
}
