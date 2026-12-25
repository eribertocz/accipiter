//! A compiled plan, as the request path holds it (REC-6, REC-8).
//!
//! The core reads only [`PlanFacts`]; the plan document itself, with its SQL and parameters,
//! goes unchanged to the executor (REC-1.3) and never to the client (REC-6.5).

use std::collections::BTreeSet;
use std::fmt;

use serde_json::Value;

use crate::{PlanLimits, PublishedTable};

/// The plan document exactly as the compiler produced it. Its `Debug` form shows nothing of it:
/// it holds the SQL (AUD-1.4, ENG-3.10).
#[derive(Clone, PartialEq, Eq)]
pub struct PlanDocument(Vec<u8>);

impl PlanDocument {
    /// The document `bytes`.
    #[must_use]
    pub const fn new(bytes: Vec<u8>) -> Self {
        Self(bytes)
    }

    /// The bytes of the document, for the executor only (REC-1.3).
    #[must_use]
    pub fn bytes(&self) -> &[u8] {
        &self.0
    }
}

impl fmt::Debug for PlanDocument {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("PlanDocument(..)")
    }
}

/// One column of the result schema of a plan (REC-8.5).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ResultColumn {
    /// Its name.
    pub name: String,
    /// Its logical type, as the plan writes it (`kind` and its parameters).
    pub logical_type: Value,
    /// Whether it may hold null.
    pub nullable: bool,
}

/// The meaning of one result column, from the description of the model the user can see
/// (RCP-2.6).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ColumnMeaning {
    /// The name of the column.
    pub name: String,
    /// Its label.
    pub label: String,
    /// Its description.
    pub description: String,
}

/// What the request path reads of a plan: never the SQL or its parameters.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PlanFacts {
    /// The dialect, which with the data source chooses the executor (REC-8.1).
    pub dialect: String,
    /// The data source.
    pub data_source: String,
    /// The columns of the result, in order (REC-8.5).
    pub result_schema: Vec<ResultColumn>,
    /// The limits the plan declares (REC-8.2).
    pub limits: PlanLimits,
    /// The `plan_hash`, which covers the SQL and its parameters (AUD-3.3).
    pub plan_hash: String,
    /// The `key` of the cache key.
    pub cache_key: String,
    /// The compiler and its version.
    pub producer: String,
    /// The codes of the warnings, for the audit log only (REC-6.6).
    pub warnings: Vec<String>,
    /// The logical names of the tables read (RCP-2.10).
    pub tables_read: BTreeSet<String>,
    /// The meaning of each column, in the order of the result (RCP-2.6).
    pub columns: Vec<ColumnMeaning>,
    /// The names of the metrics asked for (AUD-3.1).
    pub metrics: Vec<String>,
    /// The names of the dimensions asked for (AUD-3.1).
    pub dimensions: Vec<String>,
}

impl PlanFacts {
    /// The data sources the plan reads, each named as its limits and its circuit breaker name it
    /// (LIM-9.1a). A plan of unknown `versions` lists no relation it scans without columns
    /// (EXD-4.1a), so its own data source is always one of them.
    #[must_use]
    pub fn data_sources(&self, versions: &PlanVersions) -> BTreeSet<String> {
        let own = matches!(versions, PlanVersions::Unknown).then_some(self.data_source.as_str());
        self.tables_read
            .iter()
            .map(|relation| PublishedTable::data_source_of(relation, &self.data_source))
            .chain(own)
            .map(str::to_owned)
            .collect()
    }
}

/// The versions of the data a plan reads, as far as the plan states them (CCH-2.1, CCH-2.4c).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PlanVersions {
    /// `cache_key.data_versions` is null: the result is neither looked up, stored nor shared
    /// (REC-7.2, REC-9.5).
    Unknown,
    /// The key covers the versions of everything the plan reads.
    Known {
        /// The relations, as the catalog names them, that the plan reads, and those that the
        /// summaries among them are computed from; `None` when these cannot be known, and then
        /// the result is not stored.
        relations: Option<BTreeSet<String>>,
    },
}

/// A compiled plan: its document and what the request path reads of it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CompiledPlan {
    /// The plan document, for the executor.
    pub document: PlanDocument,
    /// What the request path reads.
    pub facts: PlanFacts,
}

/// One parameter of a plan (RCP-6.5a): its value is given only when the comparisons the
/// compiler lists tie it to fields and metrics none of which is personal; otherwise it is masked
/// (AUD-4.9, AUD-4.12).
#[derive(Clone, PartialEq, Eq)]
pub struct PlanParameter {
    /// `position`, from 1.
    pub position: u64,
    /// `logical_type`, as the plan writes it.
    pub logical_type: Value,
    /// The value as bound, or `None` when it is masked.
    pub value: Option<Value>,
}

/// The position and logical type only: a value never appears in a log (ENG-3.10).
impl fmt::Debug for PlanParameter {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("PlanParameter")
            .field("position", &self.position)
            .field("logical_type", &self.logical_type)
            .finish_non_exhaustive()
    }
}

/// What the auditor and operator levels of a receipt show of a regenerated plan (RCP-6.4a,
/// RCP-6.5a). Its `Debug` form shows nothing of it: it holds the SQL (ENG-3.10).
#[derive(Clone, PartialEq)]
pub struct PlanDetail {
    /// `sql`.
    pub sql: String,
    /// `parameters`, by position.
    pub parameters: Vec<PlanParameter>,
    /// `lineage`, unchanged.
    pub lineage: Value,
    /// `explanation`, unchanged.
    pub explanation: Value,
    /// `warnings`, unchanged.
    pub warnings: Value,
}

impl fmt::Debug for PlanDetail {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("PlanDetail(..)")
    }
}
