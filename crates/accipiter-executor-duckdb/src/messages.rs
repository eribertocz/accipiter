//! What the main process and a worker process say to each other (EXD-1.3, EXD-1.4).
//!
//! A worker process receives only what EXD-1.3 lists: the preparation of its engine once, then,
//! per query, the SQL of the plan, its typed parameters, the effective limits and the data
//! publication it must read. No message has a field for the token, the identity, the security
//! context or the original request, and every message refuses unknown fields.

use serde::{Deserialize, Serialize};

use crate::preparation::Preparation;

/// A message from the main process to a worker process.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "snake_case")]
pub enum Order {
    /// Prepare the engine; sent once, first (EXD-2.2, EXD-3).
    Start(StartOrder),
    /// Execute one query (EXD-1.2).
    Query(WorkerQuery),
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
    /// The typed parameters of the plan, in order, as Menura delivered them.
    pub parameters: Vec<serde_json::Value>,
    /// The effective limits of the execution (LIM-1.1).
    pub limits: EffectiveLimits,
    /// The data publication the query reads.
    pub publication: String,
}

/// The effective limits of one execution (LIM-1.1): timeout, rows, bytes and memory.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct EffectiveLimits {
    /// The timeout, in seconds.
    pub timeout_seconds: u64,
    /// The maximum number of rows of the result.
    pub max_rows: u64,
    /// The maximum size of the result, in bytes.
    pub max_result_bytes: u64,
    /// The memory cap, in bytes.
    pub memory_bytes: u64,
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
    /// Its engine is not the expected version (EXD-2.2).
    EngineVersion,
    /// The engine could not be opened or prepared (EXD-3).
    Preparation,
}

/// Why a query failed inside a worker process. It carries no message of the engine.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum QueryFailure {
    /// The query has parameters, which are bound from the next version of the executor on
    /// (EXD-5.1 to EXD-5.3).
    ParametersNotYetBound,
    /// The engine failed.
    Engine,
}

#[cfg(test)]
mod tests {
    use super::*;

    fn query() -> WorkerQuery {
        WorkerQuery {
            sql: "SELECT 1".to_owned(),
            parameters: vec![serde_json::json!({"type": "integer", "value": 1})],
            limits: EffectiveLimits {
                timeout_seconds: 30,
                max_rows: 1_000_000,
                max_result_bytes: 512 << 20,
                memory_bytes: 4 << 30,
            },
            publication: "publication-7".to_owned(),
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
            [
                "max_result_bytes",
                "max_rows",
                "memory_bytes",
                "timeout_seconds"
            ]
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
