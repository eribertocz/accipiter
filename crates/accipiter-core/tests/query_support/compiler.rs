//! The test compiler of the data request path, and what it received.

use std::collections::BTreeSet;
use std::sync::Mutex;

use accipiter_contracts::documents::request::RequestForm;
use accipiter_ports::{
    AskedFilter, ColumnMeaning, CompileFailure, CompileRequest, CompiledPlan, Compiler,
    PlanDocument, PlanFacts, PlanLimits, ResultColumn,
};

use super::{PLAN_DOCUMENT, Pace};

/// What the compiler received.
#[derive(Debug, Clone)]
pub struct Seen {
    pub question: RequestForm,
    pub time_zone: String,
    pub reference_time: String,
    pub subject: String,
    pub roles: BTreeSet<String>,
    pub attributes: std::collections::BTreeMap<String, serde_json::Value>,
    pub actor: Option<String>,
    pub model: String,
    pub manifest: String,
}

impl Seen {
    fn of(request: &CompileRequest<'_>) -> Self {
        Self {
            question: request.question.clone(),
            time_zone: request.time_zone.to_owned(),
            reference_time: request.reference_time.to_owned(),
            subject: request.identity.menura_subject(),
            roles: request.identity.roles.clone(),
            attributes: request.identity.attributes.clone(),
            actor: request.identity.actor.clone(),
            model: request.model.version().as_str().to_owned(),
            manifest: request.publication.manifest_id().as_str().to_owned(),
        }
    }
}

/// A compiler that gives one plan of the column `n`, or a set failure.
pub struct TestCompiler {
    pub failure: Mutex<Option<CompileFailure>>,
    /// Outcomes taken one per compilation, before `failure`: a failure, or none.
    pub sequence: Mutex<std::collections::VecDeque<Option<CompileFailure>>>,
    pub seen: Mutex<Vec<Seen>>,
    pub plan_limits: Mutex<PlanLimits>,
    pub column_type: Mutex<Option<serde_json::Value>>,
    /// Logical types of the column taken one per compilation, before `column_type`.
    pub column_types: Mutex<std::collections::VecDeque<serde_json::Value>>,
    pub data_source: Mutex<Option<String>>,
    /// The members of `asked.filters` given for every plan, or a failure to read them.
    pub asked_filters: Mutex<Result<Vec<AskedFilter>, CompileFailure>>,
    pub pace: Pace,
}

impl Default for TestCompiler {
    fn default() -> Self {
        Self {
            failure: Mutex::default(),
            sequence: Mutex::default(),
            seen: Mutex::default(),
            plan_limits: Mutex::default(),
            column_type: Mutex::default(),
            column_types: Mutex::default(),
            data_source: Mutex::default(),
            asked_filters: Mutex::new(Ok(Vec::new())),
            pace: Pace::default(),
        }
    }
}

impl TestCompiler {
    pub fn calls(&self) -> usize {
        self.seen.lock().unwrap().len()
    }
}

impl Compiler for TestCompiler {
    fn compile(&self, request: &CompileRequest<'_>) -> Result<CompiledPlan, CompileFailure> {
        self.pace.pass();
        self.seen.lock().unwrap().push(Seen::of(request));
        let next = self.sequence.lock().unwrap().pop_front();
        let failure = next.unwrap_or_else(|| self.failure.lock().unwrap().clone());
        if let Some(failure) = failure {
            return Err(failure);
        }
        let next_type = self.column_types.lock().unwrap().pop_front();
        let logical_type = next_type
            .or_else(|| self.column_type.lock().unwrap().clone())
            .unwrap_or_else(|| serde_json::json!({"kind": "integer", "bits": 64, "signed": true}));
        Ok(CompiledPlan {
            document: PlanDocument::new(PLAN_DOCUMENT.to_vec()),
            facts: PlanFacts {
                dialect: "test".to_owned(),
                data_source: self
                    .data_source
                    .lock()
                    .unwrap()
                    .clone()
                    .unwrap_or_else(|| "warehouse".to_owned()),
                result_schema: vec![ResultColumn {
                    name: "n".to_owned(),
                    logical_type,
                    nullable: false,
                }],
                limits: *self.plan_limits.lock().unwrap(),
                plan_hash: "a".repeat(64),
                cache_key: "b".repeat(64),
                producer: "compiler 1.0.0".to_owned(),
                warnings: vec!["WQRY-01".to_owned()],
                tables_read: BTreeSet::from(["sales.orders".to_owned()]),
                columns: vec![ColumnMeaning {
                    name: "n".to_owned(),
                    label: "Orders".to_owned(),
                    description: "Number of orders".to_owned(),
                }],
                metrics: vec!["sales.n".to_owned()],
                dimensions: Vec::new(),
            },
        })
    }

    fn asked_filters(
        &self,
        _request: &CompileRequest<'_>,
        _plan: &CompiledPlan,
    ) -> Result<Vec<AskedFilter>, CompileFailure> {
        self.asked_filters.lock().unwrap().clone()
    }
}
