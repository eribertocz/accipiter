//! What Menura says of a model without executing anything, through the real compiler, on its
//! conformance models: `describe` and `explain` give the documents Menura gives, a role changes
//! them, and no request loads a model again.

#![cfg(test)]

mod common;

use std::collections::{BTreeMap, BTreeSet};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Barrier, Mutex};

use accipiter_contracts::documents::request::RequestForm;
use accipiter_ports::{
    ActiveModel, AdoptedPublication, CatalogDocuments, CompileFailure, CompileRequest, Compiler,
    DescribeAnswer, DescribeFailure, DescribeRequest, DescribedModel, Explainer, Identity,
    IssuerId, Lane, ManifestId, ModelDescriber, ModelDescription, ModelRegistryError, ModelSources,
    ModelVersion, ModelVersions, PortFuture, StoreError, Subject, UserType, UtcTimestamp,
};
use accipiter_semantic::{LoadedModels, SemanticCompiler, SemanticDescriber};
use common::block_on;
use serde_json::{Value, json};

const MODEL: &str = "dsc-describe";
const QUERY_MODEL: &str = "slice";

fn identity(role: &str) -> Identity {
    Identity {
        issuer_id: IssuerId::new("company".to_owned()).unwrap(),
        subject: Subject::new("u-1".to_owned()).unwrap(),
        user_type: UserType::Internal,
        lane: Lane::new("screen".to_owned()),
        scopes: BTreeSet::new(),
        roles: BTreeSet::from([role.to_owned()]),
        attributes: BTreeMap::new(),
        actor: None,
        token_id: None,
        expires_at: UtcTimestamp::from_unix_nanoseconds(i128::from(i64::MAX)),
    }
}

fn version(digit: char) -> ModelVersion {
    ModelVersion::new(&digit.to_string().repeat(64)).unwrap()
}

fn active(digit: char, content: Vec<u8>) -> ActiveModel {
    let since = UtcTimestamp::from_unix_nanoseconds(0);
    ActiveModel::new(version(digit), since, content)
}

/// The catalog documents of the conformance model `name`, whose catalog state is absent.
fn catalog(name: &str) -> Option<CatalogDocuments> {
    let schema = common::file(name, "catalog-schema.json")?;
    Some(CatalogDocuments::new(schema, b"{}".to_vec()))
}

/// The registered versions: what a test sets for every version, and how often it was read.
struct Versions(Mutex<Result<Vec<u8>, ModelRegistryError>>, AtomicUsize);

impl Versions {
    fn new(content: Result<Vec<u8>, ModelRegistryError>) -> Arc<Self> {
        Arc::new(Self(Mutex::new(content), AtomicUsize::new(0)))
    }
}

impl ModelVersions for Versions {
    fn model_content<'a>(
        &'a self,
        _version: &'a ModelVersion,
    ) -> PortFuture<'a, Result<Vec<u8>, ModelRegistryError>> {
        self.1.fetch_add(1, Ordering::SeqCst);
        let content = self.0.lock().unwrap().clone();
        Box::pin(async move { content })
    }
}

/// What a registry that answers `content` makes of the description of a stored version.
fn stored(
    content: Result<Vec<u8>, ModelRegistryError>,
    catalog: &CatalogDocuments,
    identity: &Identity,
) -> Result<DescribeAnswer, DescribeFailure> {
    let describer = SemanticDescriber::new(Versions::new(content), Arc::default());
    let version = version('a');
    block_on(describer.describe(DescribeRequest {
        model: DescribedModel::Stored(&version),
        catalog,
        identity,
    }))
}

fn described(answer: Result<DescribeAnswer, DescribeFailure>) -> ModelDescription {
    match answer.unwrap() {
        DescribeAnswer::Described(description) => description,
        DescribeAnswer::Unreadable => panic!("the model is not described"),
    }
}

#[test]
fn rec_6_2_a_description_is_the_document_menura_gives_for_the_role() {
    let (Some(model), Some(catalog)) = (common::model(MODEL), catalog(MODEL)) else {
        return;
    };
    let mut documents = Vec::new();
    for role in ["analyst", "admin"] {
        let description = described(stored(Ok(model.clone()), &catalog, &identity(role)));
        let mut written: Value = serde_json::from_slice(description.document.bytes()).unwrap();
        let case = format!("cases/dsc/dsc-describe-{role}-001.describe.json");
        let expected: Value = serde_json::from_slice(&common::upstream(&case).unwrap()).unwrap();
        assert_eq!(written["model_hash"], description.model_hash);
        assert_eq!(
            written["security_fingerprint"],
            description.security_fingerprint
        );
        // The cases of Menura write `@schema` for the version of each contract.
        written["contract_version"] = json!("@schema");
        for contract in written["capabilities"]["contracts"].as_array_mut().unwrap() {
            contract["version"] = json!("@schema");
        }
        assert_eq!(written, expected, "{role}");
        documents.push(written);
    }
    assert_ne!(documents[0]["datasets"], documents[1]["datasets"]);
    assert_ne!(
        documents[0]["security_fingerprint"],
        documents[1]["security_fingerprint"]
    );
}

#[test]
fn rec_6_2_a_model_already_read_is_described_as_the_stored_one() {
    let (Some(model), Some(catalog)) = (common::model(MODEL), catalog(MODEL)) else {
        return;
    };
    let identity = identity("analyst");
    let versions = Versions::new(Err(ModelRegistryError::NotFound));
    let describer = SemanticDescriber::new(versions.clone(), Arc::default());
    let read = active('a', model.clone());
    let request = DescribeRequest {
        model: DescribedModel::Read(&read),
        catalog: &catalog,
        identity: &identity,
    };
    let description = described(block_on(describer.describe(request)));
    assert_eq!(
        description,
        described(stored(Ok(model), &catalog, &identity))
    );
    let version = version('a');
    let again = DescribeRequest {
        model: DescribedModel::Stored(&version),
        ..request
    };
    assert_eq!(description, described(block_on(describer.describe(again))));
    let reads = versions.1.load(Ordering::SeqCst);
    assert_eq!(reads, 0, "a loaded version is not read from the registry");
}

#[test]
fn rec_6_4_a_version_that_cannot_be_read_is_an_answer_and_a_failed_store_is_not() {
    let (Some(model), Some(catalog)) = (common::model(MODEL), catalog(MODEL)) else {
        return;
    };
    let analyst = identity("analyst");
    for content in [
        Err(ModelRegistryError::NotFound),
        Err(ModelRegistryError::Corrupt),
        Ok(b"model: [".to_vec()),
    ] {
        let answer = stored(content, &catalog, &analyst);
        assert_eq!(answer, Ok(DescribeAnswer::Unreadable));
    }
    let failed = ModelRegistryError::Storage(StoreError::Unavailable);
    assert_eq!(
        stored(Err(failed.clone()), &catalog, &analyst),
        Err(DescribeFailure::Registry(failed))
    );
    let other = CatalogDocuments::new(b"{}".to_vec(), b"{}".to_vec());
    assert_eq!(
        stored(Ok(model), &other, &analyst),
        Ok(DescribeAnswer::Unreadable),
        "the catalog does not admit the model"
    );
}

#[test]
fn rec_6_4_a_context_that_is_not_admitted_has_the_diagnostics_a_question_gets() {
    let (Some(model), Some(catalog)) = (common::model(MODEL), catalog(MODEL)) else {
        return;
    };
    let mut identity = identity("analyst");
    // Menura admits scalars and lists of scalars only.
    let nested = json!({"deep": {"value": "secret-7731"}});
    identity.attributes.insert("region".to_owned(), nested);
    let Err(DescribeFailure::Compiler(described)) = stored(Ok(model.clone()), &catalog, &identity)
    else {
        panic!("the context is not admitted");
    };
    let publication = publication(catalog);
    let question = question();
    let model = active('a', model);
    let request = request(&model, &publication, &question, &identity);
    let compiled = SemanticCompiler::new().compile(&request).unwrap_err();
    let codes = |failure: &CompileFailure| match failure {
        CompileFailure::Rejected { diagnostics, .. } => diagnostics.clone(),
        CompileFailure::Internal => panic!("a rejection has diagnostics"),
    };
    assert!(codes(&described)[0].code.starts_with("ESEC-"));
    assert_eq!(codes(&described), codes(&compiled));
    assert!(!format!("{described:?}").contains("secret-7731"));
}

fn publication(catalog: CatalogDocuments) -> AdoptedPublication {
    AdoptedPublication::new(
        ManifestId::new("4bf92f3577b34da6a3ce929d0e0e4736").unwrap(),
        UtcTimestamp::from_unix_nanoseconds(0),
        catalog,
    )
}

fn question() -> RequestForm {
    let question = json!({"dimensions": ["sales.region"],
        "metrics": [{"metric": "sale_count", "alias": "sale_count"}]});
    RequestForm::Query(question.as_object().unwrap().clone())
}

fn request<'a>(
    model: &'a ActiveModel,
    publication: &'a AdoptedPublication,
    question: &'a RequestForm,
    identity: &'a Identity,
) -> CompileRequest<'a> {
    CompileRequest {
        model,
        publication,
        question,
        time_zone: "UTC",
        reference_time: "2026-11-15T12:00:00Z",
        identity,
    }
}

/// The documents of the question of [`question`] for [`identity`], as Menura's own `explain`
/// gives them.
fn menura_explanation(model: &[u8], catalog: &CatalogDocuments, identity: &Identity) -> String {
    use menura_core::{CompileOptions, CompileResult, LoadOptions, explain, load, plan_json};
    let options = LoadOptions::default();
    let handle = load(model, catalog.schema(), Some(catalog.state()), &options).unwrap();
    let RequestForm::Query(query) = question() else {
        unreachable!("the question is structured")
    };
    let query = json!({"contract": "menura.query", "contract_version": "1.1.0",
        "time_zone": "UTC", "reference_time": "2026-11-15T12:00:00Z", "query": query});
    let context = json!({"contract": "menura.security_context", "contract_version": "1.1.0",
        "subject": identity.menura_subject(), "roles": identity.roles, "attributes": {}});
    let (query, context) = (query.to_string(), context.to_string());
    let options = CompileOptions::default();
    match explain(&handle, query.as_bytes(), context.as_bytes(), &options) {
        CompileResult::Plan(plan) => plan_json(&plan).unwrap(),
        CompileResult::Error(error) => panic!("{error:?}"),
    }
}

#[test]
fn rec_6_1_an_explanation_is_the_document_menura_gives_and_a_rejection_that_of_compile() {
    let (Some(content), Some(catalog)) = (common::model(QUERY_MODEL), catalog(QUERY_MODEL)) else {
        return;
    };
    let (auditor, publication) = (identity("auditor"), publication(catalog.clone()));
    let (model, question) = (active('a', content.clone()), question());
    let compiler = SemanticCompiler::new();
    let asked = request(&model, &publication, &question, &auditor);
    let explained = block_on(compiler.explain(&asked)).unwrap();
    let expected = menura_explanation(&content, &catalog, &auditor);
    assert_eq!(explained.bytes(), expected.as_bytes());
    assert!(!format!("{explained:?}").contains("SELECT"));
    let unknown = json!({"dimensions": ["sales.nowhere"],
        "metrics": [{"metric": "sale_count", "alias": "sale_count"}]});
    let unknown = RequestForm::Query(unknown.as_object().unwrap().clone());
    let stranger = identity("stranger");
    for (question, identity) in [(&unknown, &auditor), (&question, &stranger)] {
        let request = request(&model, &publication, question, identity);
        let rejected = compiler.compile(&request).unwrap_err();
        assert!(matches!(rejected, CompileFailure::Rejected { .. }));
        assert_eq!(block_on(compiler.explain(&request)).unwrap_err(), rejected);
    }
}

#[test]
fn dis_2_5a_compile_explain_describe_and_the_marks_share_one_loaded_model() {
    let (Some(content), Some(catalog)) = (common::model(QUERY_MODEL), catalog(QUERY_MODEL)) else {
        return;
    };
    let (auditor, question) = (identity("auditor"), question());
    let publication = publication(catalog.clone());
    let loaded = Arc::new(LoadedModels::new());
    let compiler = SemanticCompiler::sharing(Arc::clone(&loaded));
    let versions = Versions::new(Err(ModelRegistryError::NotFound));
    let describer = SemanticDescriber::new(versions, Arc::clone(&loaded));
    let model = active('a', content.clone());
    let plan = compiler
        .compile(&request(&model, &publication, &question, &auditor))
        .unwrap();
    // The same version with other bytes, which no registry gives: only a model that is loaded
    // again reads them.
    let unread = active('a', b"model: [".to_vec());
    let again = request(&unread, &publication, &question, &auditor);
    assert_eq!(compiler.compile(&again).unwrap().document, plan.document);
    assert!(block_on(compiler.explain(&again)).is_ok());
    assert_eq!(compiler.asked_filters(&again, &plan), Ok(Vec::new()));
    let version = version('a');
    let description = described(block_on(describer.describe(DescribeRequest {
        model: DescribedModel::Stored(&version),
        catalog: &catalog,
        identity: &auditor,
    })));
    let alone = described(stored(Ok(content), &catalog, &auditor));
    assert_eq!(description, alone);
    let another = active('b', b"model: [".to_vec());
    let another = request(&another, &publication, &question, &auditor);
    assert_eq!(compiler.compile(&another), Err(CompileFailure::Internal));
}

#[test]
fn rec_6_1_the_catalog_state_is_that_of_each_request() {
    const STATE_MODEL: &str = "cat-state-valid-001";
    let (Some(content), Some(schema), Some(state)) = (
        common::model(STATE_MODEL),
        common::file(STATE_MODEL, "catalog-schema.json"),
        common::file(STATE_MODEL, "catalog-state.json"),
    ) else {
        return;
    };
    let question = json!({"dimensions": ["orders.status"],
        "metrics": [{"metric": "total_amount", "alias": "total_amount"}]});
    let question = RequestForm::Query(question.as_object().unwrap().clone());
    let (model, analyst) = (active('a', content), identity("analyst"));
    let shared = SemanticCompiler::new();
    let mut plans = Vec::new();
    for state in [state.clone(), b"{}".to_vec(), state] {
        let publication = publication(CatalogDocuments::new(schema.clone(), state));
        let request = request(&model, &publication, &question, &analyst);
        let plan = shared.compile(&request).unwrap().document;
        let alone = SemanticCompiler::new().compile(&request).unwrap().document;
        assert_eq!(plan, alone, "a kept model changes no plan");
        plans.push(plan);
    }
    assert_eq!(plans[0], plans[2]);
    assert_ne!(plans[0], plans[1], "another state is another plan");
}

#[test]
fn rec_6_1_64_requests_at_once_get_the_answers_of_one_at_a_time() {
    let (Some(content), Some(catalog)) = (common::model(MODEL), catalog(MODEL)) else {
        return;
    };
    let roles = ["analyst", "admin", "stranger", "analyst"];
    let alone = roles.map(|role| stored(Ok(content.clone()), &catalog, &identity(role)));
    let (versions, loaded) = (Versions::new(Ok(content)), Arc::new(LoadedModels::new()));
    let describer = SemanticDescriber::new(versions.clone(), Arc::clone(&loaded));
    let together = Barrier::new(64);
    std::thread::scope(|scope| {
        for number in 0..64 {
            let (describer, together, catalog) = (&describer, &together, &catalog);
            let (role, expected) = (roles[number % 4], &alone[number % 4]);
            scope.spawn(move || {
                let (identity, version) = (identity(role), version('a'));
                together.wait();
                let answer = block_on(describer.describe(DescribeRequest {
                    model: DescribedModel::Stored(&version),
                    catalog,
                    identity: &identity,
                }));
                assert_eq!(&answer, expected, "{role}");
            });
        }
    });
    assert_eq!(versions.1.load(Ordering::SeqCst), 1, "one read");
    assert_eq!(loaded.loads(), 1, "one load");
}

#[test]
fn rec_6_1_64_simultaneous_queries_after_an_activation_load_the_model_once() {
    let (Some(content), Some(catalog)) = (common::model(QUERY_MODEL), catalog(QUERY_MODEL)) else {
        return;
    };
    let (analyst, question) = (identity("auditor"), question());
    let publication = publication(catalog);
    let loaded = Arc::new(LoadedModels::new());
    let compiler = SemanticCompiler::sharing(Arc::clone(&loaded));
    let model = active('a', content);
    let request = request(&model, &publication, &question, &analyst);
    let alone = SemanticCompiler::new().compile(&request).unwrap().document;
    let together = Barrier::new(64);
    std::thread::scope(|scope| {
        for _ in 0..64 {
            scope.spawn(|| {
                together.wait();
                assert_eq!(compiler.compile(&request).unwrap().document, alone);
            });
        }
    });
    assert_eq!(loaded.loads(), 1);
}

#[test]
fn rec_6_4_a_version_that_does_not_load_is_read_and_loaded_once() {
    let Some(catalog) = catalog(MODEL) else {
        return;
    };
    let (analyst, version) = (identity("analyst"), version('a'));
    let versions = Versions::new(Ok(b"model: [".to_vec()));
    let loaded = Arc::new(LoadedModels::new());
    let describer = SemanticDescriber::new(versions.clone(), Arc::clone(&loaded));
    for _ in 0..4 {
        let answer = block_on(describer.describe(DescribeRequest {
            model: DescribedModel::Stored(&version),
            catalog: &catalog,
            identity: &analyst,
        }));
        assert_eq!(answer, Ok(DescribeAnswer::Unreadable));
    }
    let reads = versions.1.load(Ordering::SeqCst);
    assert_eq!((reads, loaded.loads()), (1, 1));
}

#[test]
fn dis_6_5_64_freshness_requests_and_a_query_compute_the_inputs_of_a_model_once() {
    let (Some(content), Some(catalog)) = (common::model(QUERY_MODEL), catalog(QUERY_MODEL)) else {
        return;
    };
    let loaded = Arc::new(LoadedModels::new());
    let describer = SemanticDescriber::new(Versions::new(Ok(Vec::new())), Arc::clone(&loaded));
    let compiler = SemanticCompiler::sharing(Arc::clone(&loaded));
    let (analyst, question) = (identity("auditor"), question());
    let (model, publication) = (active('a', content), publication(catalog));
    let request = request(&model, &publication, &question, &analyst);
    let together = Barrier::new(65);
    std::thread::scope(|scope| {
        for _ in 0..64 {
            scope.spawn(|| {
                together.wait();
                let sources = block_on(describer.sources(&model, publication.catalog()));
                assert!(!sources.unwrap().is_empty());
            });
        }
        scope.spawn(|| {
            together.wait();
            let plan = compiler.compile(&request).unwrap();
            block_on(compiler.prepare(&request));
            compiler.asked_filters(&request, &plan).unwrap();
        });
    });
    assert_eq!((loaded.loads(), loaded.dependency_computations()), (1, 1));
}

/// The shared computation is the only one that is counted, so a question that computed the inputs
/// for itself leaves the count at 0 while the model has none, and this test fails.
#[test]
fn rec_6_1_questions_in_sql_compute_the_inputs_of_a_model_once_and_then_never() {
    let (Some(content), Some(catalog)) = (common::model(QUERY_MODEL), catalog(QUERY_MODEL)) else {
        return;
    };
    let loaded = Arc::new(LoadedModels::new());
    let compiler = SemanticCompiler::sharing(Arc::clone(&loaded));
    let (auditor, publication) = (identity("auditor"), publication(catalog));
    let model = active('a', content);
    let text = "SELECT region, AGG(sale_count) AS sales FROM slice.sales GROUP BY ALL";
    let question = RequestForm::Sql(text.to_owned().try_into().unwrap());
    let request = request(&model, &publication, &question, &auditor);
    let together = Barrier::new(16);
    std::thread::scope(|scope| {
        for _ in 0..16 {
            scope.spawn(|| {
                together.wait();
                let plan = compiler.compile(&request).unwrap();
                assert_eq!(plan.facts.metrics, ["SALE_COUNT"]);
            });
        }
    });
    assert_eq!((loaded.loads(), loaded.dependency_computations()), (1, 1));
    compiler.compile(&request).unwrap();
    assert_eq!((loaded.loads(), loaded.dependency_computations()), (1, 1));
}
