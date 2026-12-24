//! The question "values of a field" and the plan the real compiler makes of it: whatever text a
//! user narrows with, the plan has exactly one parameter more, equal to the text, and the text is
//! not in the SQL (DIS-5.3b, REC-1.3).

#![cfg(test)]

#[path = "discover_support/fixture.rs"]
mod discover_fixture;
mod discover_support;
mod isolation_support;
mod session_pin_support;
mod unwatched_support;

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use accipiter_catalog::FieldQuestions;
use accipiter_ports::{
    ActiveModel, AdoptedPublication, CatalogDocuments, CompileRequest, Compiler, DescribeAnswer,
    DescribeRequest, DescribedModel, DiscoverSettings, Identity, IssuerId, Lane, ManifestId,
    ModelRegistryError, ModelVersion, ModelVersions, PortFuture, Scope, Subject, UserType,
    UtcTimestamp, ValuesAsked, ValuesQuestions as _,
};
use discover_fixture::DISCOVER;
use isolation_support::lake::{catalog_schema, catalog_state};
use proptest::prelude::*;
use serde_json::Value;
use session_pin_support::block_on;

/// The versions of the registry, which this test does not read.
struct NoVersions;

impl ModelVersions for NoVersions {
    fn model_content<'a>(
        &'a self,
        _version: &'a ModelVersion,
    ) -> PortFuture<'a, Result<Vec<u8>, ModelRegistryError>> {
        Box::pin(async { Err(ModelRegistryError::NotFound) })
    }
}

fn reader() -> Identity {
    Identity {
        issuer_id: IssuerId::new("dev".to_owned()).unwrap(),
        subject: Subject::new("reader-1".to_owned()).unwrap(),
        user_type: UserType::Internal,
        lane: Lane::new("screen".to_owned()),
        scopes: BTreeSet::<Scope>::new(),
        roles: BTreeSet::from(["analyst".to_owned()]),
        attributes: BTreeMap::from([("region".to_owned(), "NORTH".into())]),
        actor: None,
        token_id: None,
        expires_at: UtcTimestamp::from_unix_nanoseconds(i128::from(i64::MAX)),
    }
}

/// The compiler over the discover model, and its catalog document for the reader.
struct Plans {
    compiler: Arc<accipiter_semantic::SemanticCompiler>,
    model: ActiveModel,
    publication: AdoptedPublication,
    identity: Identity,
    description: Vec<u8>,
}

impl Plans {
    fn new() -> Self {
        let (compiler, discover) =
            unwatched_support::over_models(Arc::new(NoVersions), DiscoverSettings::default());
        let since = UtcTimestamp::from_unix_nanoseconds(0);
        let version = ModelVersion::new(&"a".repeat(64)).unwrap();
        let model = ActiveModel::new(version, since, isolation_support::model(&DISCOVER));
        let catalog = CatalogDocuments::new(catalog_schema(&DISCOVER), catalog_state(&DISCOVER, 1));
        let publication = AdoptedPublication::new(
            ManifestId::new("3c3c3c3c3c3c3c3c3c3c3c3c3c3c3c3c").unwrap(),
            since,
            catalog,
        );
        let identity = reader();
        let described = block_on(discover.describer.describe(DescribeRequest {
            model: DescribedModel::Read(&model),
            catalog: publication.catalog(),
            identity: &identity,
        }));
        let DescribeAnswer::Described(description) = described.unwrap() else {
            panic!("the model is not described");
        };
        let description = description.document.bytes().to_vec();
        Self {
            compiler,
            model,
            publication,
            identity,
            description,
        }
    }

    /// The SQL of the plan of the cities that contain `contains`, and the values it binds.
    fn plan(&self, contains: Option<&str>) -> (String, Vec<Value>) {
        let asked = ValuesAsked {
            field: "PLACES.CITY".to_owned(),
            contains: contains.map(str::to_owned),
            filter: None,
            limit: 10,
        };
        let question = FieldQuestions.question(&self.description, &asked).unwrap();
        let plan = self.compiler.compile(&CompileRequest {
            model: &self.model,
            publication: &self.publication,
            question: &question,
            time_zone: "UTC",
            reference_time: "2026-12-01T00:00:00Z",
            identity: &self.identity,
        });
        let plan: Value = serde_json::from_slice(plan.unwrap().document.bytes()).unwrap();
        let sql = plan["sql"].as_str().unwrap().to_owned();
        let parameters = plan["parameters"].as_array().unwrap();
        let values = parameters.iter().map(|one| one["value"].clone());
        (sql, values.collect())
    }

    /// Asserts that `text` is bound once and changes nothing else of the plan.
    fn assert_bound(&self, text: &str) {
        let (_, without) = self.plan(None);
        let (sql, mut bound) = self.plan(Some(text));
        let at = bound.iter().position(|value| value == text);
        let at = at.unwrap_or_else(|| panic!("{text:?} is not bound in {bound:?}"));
        bound.remove(at);
        assert_eq!(bound, without, "{text:?} binds something more");
        assert_eq!(sql, self.plan(Some("other")).0, "{text:?} changes the SQL");
    }
}

#[test]
fn dis_5_3b_each_hostile_text_is_one_bound_parameter() {
    let plans = Plans::new();
    for text in [
        "'",
        "''",
        "\\",
        "\\'",
        "%",
        "_",
        "50%_o'x",
        "--",
        "-- x\n",
        "/*",
        "*/",
        "/* ' */",
        "\n",
        "\r\n",
        "\u{0}",
        "\u{1}",
        "\u{7f}",
        "\"",
        "$1",
        "?",
        "') OR TRUE --",
        "'; DROP TABLE x; --",
        "NORTH",
        "\u{2028}",
        "İ",
        "ß",
        "😀",
    ] {
        plans.assert_bound(text);
    }
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(256))]

    #[test]
    fn dis_5_3b_any_text_is_one_bound_parameter(
        texts in prop::collection::vec("[\\x00-\\x7f'\"%_\\\\áß\u{2028}😀-]{1,200}", 1..4),
    ) {
        thread_local!(static PLANS: Plans = Plans::new());
        PLANS.with(|plans| texts.iter().for_each(|text| plans.assert_bound(text)));
    }
}
