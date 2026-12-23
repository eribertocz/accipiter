//! The part of a compiled Menura plan the executor reads (Menura PLN-1): the SQL, its
//! parameters, its result schema, its limits, its data source, the relations its lineage
//! names and the data versions of its cache key. The rest of the plan is not the executor's.

use std::collections::BTreeSet;
use std::time::Duration;

use accipiter_ports::{PlanLimits, PublishedTable};
use serde::{Deserialize, Serialize};

use crate::logical_type::LogicalType;

/// A compiled plan as the executor runs it. It is read from the plan document of Menura; the
/// members the executor does not need are ignored.
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct ExecutablePlan {
    /// The logical data source, the name of the default database (EXD-4.1, EXD-4.11).
    pub data_source: String,
    /// The SQL, sent as it is (EXD-5.1, REC-1.3).
    pub sql: String,
    /// The parameters, by position (EXD-5.1).
    pub parameters: Vec<PlanParameter>,
    /// The columns of the result (EXD-5.5, REC-8.5).
    pub result_schema: Vec<ResultColumn>,
    /// The limits the plan declares (LIM-6.1).
    pub limits: DeclaredLimits,
    /// The lineage, from which the tables the request needs are read (EXD-4.1).
    pub lineage: Vec<LineageEntry>,
    /// The cache key, whose data versions the executor guarantees (EXD-4.6).
    pub cache_key: CacheKey,
}

impl ExecutablePlan {
    /// Reads the plan document `json`.
    ///
    /// # Errors
    ///
    /// The error of `serde_json` when it is not a plan.
    pub fn from_json(json: &[u8]) -> serde_json::Result<Self> {
        serde_json::from_slice(json)
    }

    /// The relations the plan needs: the `source` values of `lineage[].physical_inputs` and of
    /// `cache_key.data_versions`, in order and without duplicates (EXD-4.1, Menura PLN-4.5,
    /// PLN-3.3).
    #[must_use]
    pub fn needed_sources(&self) -> BTreeSet<String> {
        let inputs = self
            .lineage
            .iter()
            .flat_map(|entry| &entry.physical_inputs)
            .map(|input| input.source.as_str());
        let versions = self
            .cache_key
            .data_versions
            .as_ref()
            .map(|versions| versions.iter().map(|version| version.source.as_str()));
        PublishedTable::needed_sources(inputs, versions)
    }

    /// The limits the plan declares, for the limits component (LIM-6.1).
    #[must_use]
    pub fn plan_limits(&self) -> PlanLimits {
        PlanLimits {
            timeout: Some(Duration::from_millis(self.limits.timeout_ms)),
            max_rows: self.limits.max_rows,
        }
    }
}

/// One parameter: its position, its logical type and its value in the form of Menura CON-4.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PlanParameter {
    /// The position, from 1.
    pub position: u32,
    /// The logical type.
    pub logical_type: LogicalType,
    /// The value, encoded as Menura CON-4 states.
    pub value: serde_json::Value,
}

/// One column of `result_schema`.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct ResultColumn {
    /// Its name.
    pub name: String,
    /// Its logical type.
    pub logical_type: LogicalType,
    /// Whether it may hold NULL.
    pub nullable: bool,
}

/// The `limits` of a plan.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
pub struct DeclaredLimits {
    /// The time limit, in milliseconds.
    pub timeout_ms: u64,
    /// The maximum of rows, `None` for none beyond the query's own.
    pub max_rows: Option<u64>,
}

/// One entry of `lineage`.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct LineageEntry {
    /// The catalog columns read to compute the column.
    pub physical_inputs: Vec<PhysicalInput>,
}

/// One catalog column read.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct PhysicalInput {
    /// The relation, as the catalog names it.
    pub source: String,
}

/// The `cache_key` of a plan, of which the executor reads only `data_versions`.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct CacheKey {
    /// The version of every period read, or `None` when the plan is tied to no version
    /// (Menura PLN-3.3, EXE-7.3).
    pub data_versions: Option<Vec<DataVersion>>,
}

/// One entry of `data_versions`.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct DataVersion {
    /// The relation, as the catalog names it.
    pub source: String,
    /// The period, or `*`.
    pub period: String,
    /// The version read.
    pub version: VersionToken,
}

/// A data version of the catalog state, `{origin, snapshot}` (Menura PLN-3.3). For a table of
/// a Mergus publication, `snapshot` is its `data_token`, or, for a named period, the catalog
/// version in which that period last changed (MG-REQ-0218).
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct VersionToken {
    /// The storage and environment the version comes from.
    pub origin: String,
    /// The immutable state of the relation.
    pub snapshot: String,
}

#[cfg(test)]
mod tests {
    use super::*;

    fn plan() -> ExecutablePlan {
        ExecutablePlan::from_json(
            serde_json::json!({
                "contract": "menura.compiled_plan",
                "data_source": "conformance:sample",
                "sql": "SELECT 1",
                "parameters": [],
                "result_schema": [{"name": "n", "role": "metric",
                    "logical_type": {"kind": "integer", "bits": 32, "signed": true},
                    "physical_type": "INTEGER", "nullable": false}],
                "limits": {"timeout_ms": 30000, "max_rows": null},
                "cache_key": {"key": "k", "plan_hash": "p", "data_versions": [
                    {"source": "shop.orders", "period": "*",
                     "version": {"origin": "ducklake:prod", "snapshot": "7"}},
                    {"source": "shop.visits", "period": "2026-11-01",
                     "version": {"origin": "ducklake:prod", "snapshot": "6"}}]},
                "lineage": [
                    {"output": "n", "physical_inputs": [
                        {"source": "shop.orders", "column": "b"},
                        {"source": "shop.balances", "column": "a"},
                        {"source": "shop.orders", "column": "a"}]}
                ]
            })
            .to_string()
            .as_bytes(),
        )
        .unwrap()
    }

    #[test]
    fn exd_4_1_the_needed_tables_are_those_of_the_lineage_and_of_the_data_versions() {
        let sources: Vec<String> = plan().needed_sources().into_iter().collect();
        assert_eq!(sources, ["shop.balances", "shop.orders", "shop.visits"]);
    }

    #[test]
    fn exd_4_6_the_data_versions_of_the_cache_key_are_read() {
        let versions = plan().cache_key.data_versions.unwrap();
        let version = |source: &str, period: &str, snapshot: &str| DataVersion {
            source: source.to_owned(),
            period: period.to_owned(),
            version: VersionToken {
                origin: "ducklake:prod".to_owned(),
                snapshot: snapshot.to_owned(),
            },
        };
        assert_eq!(
            versions,
            [
                version("shop.orders", "*", "7"),
                version("shop.visits", "2026-11-01", "6"),
            ]
        );
    }

    #[test]
    fn exd_6_1_the_plan_declares_its_time_and_no_maximum_of_rows() {
        let limits = plan().plan_limits();
        assert_eq!(limits.timeout, Some(Duration::from_secs(30)));
        assert_eq!(limits.max_rows, None);
    }
}
