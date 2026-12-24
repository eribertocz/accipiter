//! The test compiler of the data request path, and what it received.

use std::collections::BTreeSet;
use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering};

use accipiter_contracts::documents::request::RequestForm;
use accipiter_ports::{
    AskedFilter, ColumnMeaning, CompileFailure, CompileRequest, CompiledPlan, Compiler, PlanDetail,
    PlanDocument, PlanFacts, PlanLimits, PlanParameter, PlanVersions, PortFuture, ResultColumn,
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

/// The producer of the plans of [`TestCompiler`].
pub const PRODUCER: &str = "compiler 1.0.0";

/// The SQL of the detail of every plan: it names no value.
pub const DETAIL_SQL: &str = "SELECT count(*) AS n FROM sales.orders WHERE region = $1";

/// The text `set`, or `default` when none is set.
fn or(set: &Mutex<Option<String>>, default: &str) -> String {
    set.lock()
        .unwrap()
        .clone()
        .unwrap_or_else(|| default.to_owned())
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
    /// The `plan_hash` of every plan, in place of 64 `a`.
    pub plan_hash: Mutex<Option<String>>,
    /// The producer of every plan, in place of `compiler 1.0.0`.
    pub producer: Mutex<Option<String>>,
    /// The value the detail shows for its parameter; masked when none is set.
    pub parameter_value: Mutex<Option<serde_json::Value>>,
    /// The members of `asked.filters` given for every plan, or a failure to read them.
    pub asked_filters: Mutex<Result<Vec<AskedFilter>, CompileFailure>>,
    /// The `key` of the cache key of every plan, in place of 64 `b`.
    pub cache_key: Mutex<Option<String>>,
    /// The relations every plan reads, in place of `sales.orders`.
    pub tables_read: Mutex<Option<BTreeSet<String>>>,
    /// What every plan states of the versions of its data; none by default.
    pub versions: Mutex<PlanVersions>,
    /// How many requests were prepared and not yet compiled.
    pub prepared: AtomicUsize,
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
            plan_hash: Mutex::default(),
            producer: Mutex::default(),
            parameter_value: Mutex::default(),
            asked_filters: Mutex::new(Ok(Vec::new())),
            cache_key: Mutex::default(),
            tables_read: Mutex::default(),
            versions: Mutex::new(PlanVersions::Unknown),
            prepared: AtomicUsize::new(0),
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
        let prepared = self.prepared.fetch_sub(1, Ordering::SeqCst);
        assert!(prepared > 0, "it was not prepared");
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
                plan_hash: or(&self.plan_hash, &"a".repeat(64)),
                cache_key: or(&self.cache_key, &"b".repeat(64)),
                producer: or(&self.producer, PRODUCER),
                warnings: vec!["WQRY-01".to_owned()],
                tables_read: self
                    .tables_read
                    .lock()
                    .unwrap()
                    .clone()
                    .unwrap_or_else(|| BTreeSet::from(["sales.orders".to_owned()])),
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

    fn producer(&self) -> Option<String> {
        Some(or(&self.producer, PRODUCER))
    }

    fn detail(
        &self,
        _request: &CompileRequest<'_>,
        plan: &CompiledPlan,
    ) -> Result<PlanDetail, CompileFailure> {
        assert_eq!(plan.document.bytes(), PLAN_DOCUMENT);
        let mut detail = Self::plan_detail();
        detail.parameters[0].value = self.parameter_value.lock().unwrap().clone();
        Ok(detail)
    }

    fn prepare<'a>(&'a self, _request: &'a CompileRequest<'a>) -> PortFuture<'a, ()> {
        Box::pin(async {
            self.prepared.fetch_add(1, Ordering::SeqCst);
        })
    }

    fn versions<'a>(
        &'a self,
        _request: &'a CompileRequest<'a>,
        _plan: &'a CompiledPlan,
    ) -> PortFuture<'a, PlanVersions> {
        let versions = self.versions.lock().unwrap().clone();
        Box::pin(std::future::ready(versions))
    }

    fn asked_filters(
        &self,
        _request: &CompileRequest<'_>,
        _plan: &CompiledPlan,
    ) -> Result<Vec<AskedFilter>, CompileFailure> {
        self.asked_filters.lock().unwrap().clone()
    }
}

impl TestCompiler {
    /// The detail of every plan: one parameter, masked, and the lineage, explanation and
    /// warnings of the plan.
    pub fn plan_detail() -> PlanDetail {
        PlanDetail {
            sql: DETAIL_SQL.to_owned(),
            parameters: vec![PlanParameter {
                position: 1,
                logical_type: serde_json::json!({"kind": "string"}),
                value: None,
            }],
            lineage: serde_json::json!([{"output": "n", "model_inputs": ["sales.n"]}]),
            explanation: serde_json::json!([{"stage": "plan", "decision": "count"}]),
            warnings: serde_json::json!([{"code": "WQRY-01"}]),
        }
    }
}
