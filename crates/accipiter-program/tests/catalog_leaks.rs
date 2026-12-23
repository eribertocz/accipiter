//! Nothing that a user may not see reaches them through the functions over the catalog: a
//! property test over generated models, roles and requests, with Menura's real `describe` and
//! the components the program wires (DIS-1.1 to DIS-1.3a).

#![cfg(test)]

mod discover_support;

use std::collections::BTreeSet;
use std::sync::Arc;

use accipiter_contracts::discover::{CombinableBody, DiscoverBody, DiscoverRejection, ElementBody};
use accipiter_contracts::stage_one::RequestSizeLimit;
use accipiter_core::DiscoverComponents;
use accipiter_ports::{
    ActiveModel, CatalogDocuments, CatalogKey, CatalogPage, CatalogPageRequest, CatalogRefusal,
    CatalogView, DescribeAnswer, DescribeRequest, DescribedModel, Identity, IssuerId,
    KnownVersions, Lane, ModelDescription, ModelRegistryError, ModelVersion, ModelVersions,
    PageLimit, PortFuture, Subject, UserCatalog, UserType, UtcTimestamp,
};
use proptest::prelude::*;
use serde_json::{Value, json};

/// The roles that may read an element. The role `nobody`, which no request has, reads them all,
/// so that a dataset and a field of it always share one, as Menura requires.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Readers {
    Everyone,
    Analyst,
    Keeper,
    Nobody,
}

impl Readers {
    fn roles(self) -> Vec<&'static str> {
        match self {
            Self::Everyone => vec!["analyst", "keeper", "nobody"],
            Self::Analyst => vec!["analyst", "nobody"],
            Self::Keeper => vec!["keeper", "nobody"],
            Self::Nobody => vec!["nobody"],
        }
    }

    fn include(self, role: &str) -> bool {
        self.roles().contains(&role)
    }
}

/// A dataset with its fields, the first of which is its key. Every element has a number of its
/// own, which its name carries, so that adding one renames none. The names are in upper case, as
/// Menura writes references, so that `describe` gives them back unchanged.
#[derive(Debug, Clone)]
struct TestDataset {
    number: usize,
    readers: Readers,
    fields: Vec<(usize, Readers)>,
}

/// A model: its datasets, the joins from one to another and the metrics, each with the field it
/// counts. A join and a metric name their datasets by place.
#[derive(Debug, Clone)]
struct TestModel {
    datasets: Vec<TestDataset>,
    joins: Vec<(usize, usize, usize)>,
    metrics: Vec<(usize, usize, usize)>,
}

fn dataset_name(number: usize) -> String {
    format!("DATASET{number:03}Z")
}

fn field_name(number: usize) -> String {
    format!("FIELD{number:03}Z")
}

fn metric_name(number: usize) -> String {
    format!("METRIC{number:03}Z")
}

fn extension(data: &Value) -> Value {
    json!([{"vendor_name": "COMMON", "data": data.to_string()}])
}

fn expression(text: &str) -> Value {
    json!({"dialects": [{"dialect": "ANSI_SQL", "expression": text}]})
}

impl TestDataset {
    /// The roles that read this dataset and are among `readers`.
    fn common(&self, readers: Readers) -> Vec<&'static str> {
        let mut roles = self.readers.roles();
        roles.retain(|role| readers.include(role));
        roles
    }

    /// The model gives a field its own roles only when they differ from those of its dataset.
    fn document(&self) -> Value {
        let name = dataset_name(self.number);
        let field = |(number, _): &(usize, Readers)| {
            let name = field_name(*number);
            json!({"name": name, "expression": expression(&name), "label": format!("the {name}")})
        };
        let restricted: Vec<Value> = self
            .fields
            .iter()
            .map(|(number, readers)| (field_name(*number), self.common(*readers)))
            .filter(|(_, roles)| *roles != self.readers.roles())
            .map(|(name, roles)| json!({"names": [name], "roles": roles}))
            .collect();
        let mut access = json!({"mode": "roles", "roles": self.readers.roles()});
        if !restricted.is_empty() {
            access["fields"] = json!(restricted);
        }
        json!({
            "name": name,
            "source": format!("main.{name}"),
            "description": format!("rows of {name}"),
            "primary_key": [field_name(self.fields[0].0)],
            "fields": self.fields.iter().map(field).collect::<Vec<_>>(),
            "custom_extensions":
                extension(&json!({"namespace": "menura", "version": 1, "access": access})),
        })
    }

    fn relation(&self) -> Value {
        let column = |(number, _): &(usize, Readers)| {
            json!({"name": field_name(*number), "nullable": false, "physical_type": "INTEGER",
                "logical_type": {"kind": "integer", "bits": 32, "signed": true}})
        };
        json!({
            "source": format!("main.{}", dataset_name(self.number)),
            "columns": self.fields.iter().map(column).collect::<Vec<_>>(),
        })
    }
}

impl TestModel {
    fn field(&self, dataset: usize, field: usize) -> (&TestDataset, String, Readers) {
        let dataset = &self.datasets[dataset];
        let (number, readers) = dataset.fields[field];
        (dataset, field_name(number), readers)
    }

    fn document(&self) -> Vec<u8> {
        let join = |(number, from, to): &(usize, usize, usize)| {
            let ((from, column, _), (to, key, _)) = (self.field(*from, 0), self.field(*to, 0));
            json!({"name": format!("join{number:03}z"), "from": dataset_name(from.number),
                "to": dataset_name(to.number), "from_columns": [column], "to_columns": [key]})
        };
        let metric = |(number, dataset, field): &(usize, usize, usize)| {
            let (dataset, field, _) = self.field(*dataset, *field);
            let count = format!("COUNT({}.{field})", dataset_name(dataset.number));
            json!({"name": metric_name(*number), "expression": expression(&count)})
        };
        let security = json!({"namespace": "menura", "version": 1, "security_context":
            {"roles": ["analyst", "keeper", "nobody"], "attributes": []}});
        let mut model = json!({
            "name": "generated",
            "custom_extensions": extension(&security),
            "datasets": self.datasets.iter().map(TestDataset::document).collect::<Vec<_>>(),
        });
        if !self.joins.is_empty() {
            model["relationships"] = self.joins.iter().map(join).collect();
        }
        if !self.metrics.is_empty() {
            model["metrics"] = self.metrics.iter().map(metric).collect();
        }
        let document = json!({"version": "0.1.1", "semantic_model": [model]});
        document.to_string().into_bytes()
    }

    fn catalog(&self) -> CatalogDocuments {
        let mut relations: Vec<Value> = self.datasets.iter().map(TestDataset::relation).collect();
        relations.sort_by_key(|relation| relation["source"].as_str().unwrap().to_owned());
        let schema = json!({
            "contract": "menura.catalog_schema",
            "contract_version": "1.1.0",
            "document_id": {"origin": "generated", "snapshot": "1"},
            "engine": {"name": "duckdb", "version": "2.0.0"},
            "relations": relations,
        });
        CatalogDocuments::new(schema.to_string().into_bytes(), b"{}".to_vec())
    }

    /// The names of every element, each with the reference and the kind a request gives it.
    fn elements(&self) -> Vec<(&'static str, String, String)> {
        let mut elements = Vec::new();
        for dataset in &self.datasets {
            let name = dataset_name(dataset.number);
            elements.push(("dataset", name.clone(), name.clone()));
            for (number, _) in &dataset.fields {
                let field = field_name(*number);
                elements.push(("field", format!("{name}.{field}"), field));
            }
        }
        for (number, _, _) in &self.metrics {
            let name = metric_name(*number);
            elements.push(("metric", name.clone(), name));
        }
        elements
    }

    /// The model with elements that `role` may not read, each placed by `place`: a dataset with
    /// a join to and from the others, a field in each dataset, and a metric over each of them.
    fn with_hidden(&self, role: &str, place: usize) -> Self {
        let hidden = if role == "analyst" {
            Readers::Keeper
        } else {
            Readers::Analyst
        };
        let mut model = self.clone();
        for (index, dataset) in model.datasets.iter_mut().enumerate() {
            // After the key: the key stays the first field, and the metrics keep their fields.
            dataset.fields.push((800 + index, hidden));
        }
        for index in 0..self.datasets.len() {
            let field = model.datasets[index].fields.len() - 1;
            let at = (place + index) % (model.metrics.len() + 1);
            model.metrics.insert(at, (800 + index, index, field));
        }
        let secret = model.datasets.len();
        model.datasets.push(TestDataset {
            number: 900,
            readers: hidden,
            fields: vec![(900, Readers::Everyone), (901, Readers::Everyone)],
        });
        model
            .metrics
            .insert(place % (model.metrics.len() + 1), (900, secret, 1));
        let other = place % secret;
        model
            .joins
            .insert(place % (model.joins.len() + 1), (900, secret, other));
        // The place of the hidden dataset moves those after it.
        let at = place % (secret + 1);
        let dataset = model.datasets.pop().unwrap();
        model.datasets.insert(at, dataset);
        let moved = |index: usize| match index {
            _ if index == secret => at,
            _ if index >= at => index + 1,
            _ => index,
        };
        for (_, from, to) in &mut model.joins {
            (*from, *to) = (moved(*from), moved(*to));
        }
        for (_, dataset, _) in &mut model.metrics {
            *dataset = moved(*dataset);
        }
        model
    }
}

fn readers() -> impl Strategy<Value = Readers> {
    prop_oneof![
        3 => Just(Readers::Everyone),
        1 => Just(Readers::Analyst),
        1 => Just(Readers::Keeper),
        1 => Just(Readers::Nobody),
    ]
}

/// Up to five datasets of up to four fields, each join from a dataset to an earlier one.
fn models() -> impl Strategy<Value = TestModel> {
    let dataset = (readers(), prop::collection::vec(readers(), 1..4));
    let place = || any::<prop::sample::Index>();
    (
        prop::collection::vec(dataset, 1..6),
        prop::collection::vec((place(), place()), 0..6),
        prop::collection::vec((place(), place()), 0..6),
    )
        .prop_map(|(datasets, joins, metrics)| {
            let mut numbers = 0..;
            let datasets: Vec<TestDataset> = datasets
                .into_iter()
                .enumerate()
                .map(|(number, (readers, fields))| TestDataset {
                    number,
                    readers,
                    fields: fields
                        .into_iter()
                        .map(|readers| (numbers.next().unwrap(), readers))
                        .collect(),
                })
                .collect();
            let pairs: BTreeSet<(usize, usize)> = joins
                .into_iter()
                .filter_map(|(from, to)| {
                    let from = from.index(datasets.len());
                    (from > 0).then(|| (from, to.index(from)))
                })
                .collect();
            let joins = pairs.into_iter().enumerate();
            let joins = joins
                .map(|(number, (from, to))| (number, from, to))
                .collect();
            let metrics = metrics.into_iter().enumerate();
            let metrics = metrics
                .map(|(number, (dataset, field))| {
                    let dataset = dataset.index(datasets.len());
                    (number, dataset, field.index(datasets[dataset].fields.len()))
                })
                .collect();
            TestModel {
                datasets,
                joins,
                metrics,
            }
        })
}

struct NoVersions;

impl ModelVersions for NoVersions {
    fn model_content<'a>(
        &'a self,
        _version: &'a ModelVersion,
    ) -> PortFuture<'a, Result<Vec<u8>, ModelRegistryError>> {
        Box::pin(async { Err(ModelRegistryError::NotFound) })
    }
}

fn identity(subject: &str, role: &str) -> Identity {
    Identity {
        issuer_id: IssuerId::new("company".to_owned()).unwrap(),
        subject: Subject::new(subject.to_owned()).unwrap(),
        user_type: UserType::Internal,
        lane: Lane::new("screen".to_owned()),
        scopes: BTreeSet::new(),
        roles: BTreeSet::from([role.to_owned()]),
        attributes: std::collections::BTreeMap::new(),
        actor: None,
        token_id: None,
        expires_at: UtcTimestamp::from_unix_nanoseconds(0),
    }
}

/// What a user is given for one model.
struct Given {
    description: ModelDescription,
    catalog: Arc<dyn UserCatalog>,
}

fn given(components: &DiscoverComponents, model: &TestModel, digit: char, role: &str) -> Given {
    given_to(components, model, digit, &identity("alice", role))
}

fn given_to(
    components: &DiscoverComponents,
    model: &TestModel,
    digit: char,
    identity: &Identity,
) -> Given {
    let version = ModelVersion::new(&digit.to_string().repeat(64)).unwrap();
    let read = ActiveModel::new(
        version.clone(),
        UtcTimestamp::from_unix_nanoseconds(0),
        model.document(),
    );
    let catalog = model.catalog();
    let answer = components.describer.describe(DescribeRequest {
        model: DescribedModel::Read(&read),
        catalog: &catalog,
        identity,
    });
    let runtime = tokio::runtime::Builder::new_current_thread()
        .build()
        .unwrap();
    let DescribeAnswer::Described(description) = runtime.block_on(answer).unwrap() else {
        panic!("Menura does not read the model");
    };
    let key = CatalogKey {
        version: &version,
        catalog: &catalog,
        identity,
    };
    let catalog = components.catalogs.keep(&key, &description).unwrap();
    Given {
        description,
        catalog,
    }
}

/// The answer of a function, or its refusal, as a client reads it.
fn written<T: serde::Serialize>(answer: Result<T, CatalogRefusal>) -> Value {
    match answer {
        Ok(answer) => serde_json::to_value(answer).unwrap(),
        Err(refusal) => json!({"refused": format!("{refusal:?}")}),
    }
}

fn body<B: DiscoverBody>(body: &Value) -> Result<B, DiscoverRejection> {
    let bytes = body.to_string().into_bytes();
    B::read(&bytes, RequestSizeLimit::DEFAULT).map(|(body, _, _)| body)
}

/// Every page of the catalog in both views, in pages of `limit`.
fn pages(catalog: &dyn UserCatalog, limit: u64) -> Vec<Value> {
    let mut pages = Vec::new();
    for view in [CatalogView::Full, CatalogView::List] {
        let mut cursor = None;
        loop {
            let request = CatalogPageRequest {
                view,
                limit: PageLimit::new(limit).unwrap(),
                cursor,
                known: KnownVersions::These(Vec::new()),
            };
            let CatalogPage::Page(page) = catalog.page(None, &request).unwrap() else {
                panic!("the client knows no version");
            };
            cursor = page
                .next_cursor
                .as_ref()
                .map(|next| next.as_str().to_owned());
            pages.push(serde_json::to_value(&page).unwrap());
            if cursor.is_none() {
                break;
            }
        }
    }
    pages
}

/// What the user of `given` receives when they ask for everything `model` has, authorized or
/// not: every page, every element, and what combines with every metric and pair of metrics.
fn answers(given: &Given, model: &TestModel, limit: u64) -> Vec<(String, Value)> {
    let catalog = given.catalog.as_ref();
    let mut answers: Vec<(String, Value)> = pages(catalog, limit)
        .into_iter()
        .enumerate()
        .map(|(number, page)| (format!("page {number}"), page))
        .collect();
    let elements = model.elements();
    for (kind, reference, _) in &elements {
        let asked: ElementBody = body(&json!({"kind": kind, "reference": reference})).unwrap();
        let answer = written(catalog.element(None, &asked));
        answers.push((format!("{kind} {reference}"), answer));
    }
    let metrics = elements.iter().filter(|(kind, _, _)| *kind == "metric");
    let metrics: Vec<&String> = metrics.map(|(_, reference, _)| reference).collect();
    for (index, first) in metrics.iter().enumerate() {
        for second in &metrics[index..] {
            let mut asked = vec![first, second];
            asked.dedup();
            let asked: CombinableBody = body(&json!({"metrics": asked})).unwrap();
            let answer = written(catalog.combinable(None, &asked));
            answers.push((format!("{first} and {second}"), answer));
        }
    }
    answers
}

/// `answer` without what DIS-2.2a makes of the whole model: its version, that of the catalog
/// and the cursor.
fn without_versions(mut answer: Value) -> Value {
    for name in ["model", "catalog_version", "next_cursor"] {
        answer.as_object_mut().unwrap().remove(name);
    }
    answer
}

/// One dataset with a field, and the metric `METRIC000Z` for `readers` beside one for everyone.
fn two_metrics(readers: Readers) -> TestModel {
    let fields = vec![(0, Readers::Everyone), (1, readers)];
    TestModel {
        datasets: vec![TestDataset {
            number: 0,
            readers: Readers::Everyone,
            fields,
        }],
        joins: Vec::new(),
        metrics: vec![(0, 0, 1), (1, 0, 0)],
    }
}

// Covers: behavior/discover/catalog.md#5
#[test]
fn dis_2_2_two_users_with_the_same_permissions_have_the_same_catalog() {
    let model = two_metrics(Readers::Analyst);
    let answers_to = |subject: &str, role: &str| {
        // Each user asks a replica of their own, so that nothing kept is shared.
        let (_, components) = discover_support::over_models(Arc::new(NoVersions));
        let given = given_to(&components, &model, 'a', &identity(subject, role));
        answers(&given, &model, 1)
    };
    let alice = answers_to("alice", "analyst");
    assert!(alice[0].1["catalog_version"].is_string());
    assert_eq!(alice, answers_to("luis", "analyst"));
    let keeper = answers_to("alice", "keeper");
    assert_ne!(
        alice[0].1["catalog_version"],
        keeper[0].1["catalog_version"]
    );
}

// Covers: behavior/discover/values-and-freshness.md#7
#[test]
fn dis_8_4_a_metric_the_user_lost_and_one_that_is_gone_are_the_same_news() {
    let (_, components) = discover_support::over_models(Arc::new(NoVersions));
    let before = given(&components, &two_metrics(Readers::Everyone), 'a', "analyst");
    let lost = given(&components, &two_metrics(Readers::Keeper), 'b', "analyst");
    let mut without = two_metrics(Readers::Everyone);
    without.datasets[0].fields.pop();
    without.metrics.remove(0);
    let gone = given(&components, &without, 'c', "analyst");
    let news = |after: &Given| {
        let catalogs = &components.catalogs;
        let changes = catalogs.changes(&before.description, &after.description);
        serde_json::to_value(changes.unwrap()).unwrap()
    };
    let removed = |kind: &str, reference: &str| json!({"kind": kind, "reference": reference, "change": "removed"});
    let expected = json!([
        removed("field", "DATASET000Z.FIELD001Z"),
        removed("metric", "METRIC000Z"),
    ]);
    assert_eq!(news(&lost), expected);
    assert_eq!(news(&gone), expected);
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(96))]

    #[test]
    fn dis_1_1_no_answer_holds_a_name_that_describe_does_not_give_the_user(
        model in models(),
        limit in 1_u64..8,
        keeper in any::<bool>(),
    ) {
        let role = if keeper { "keeper" } else { "analyst" };
        let (_, components) = discover_support::over_models(Arc::new(NoVersions));
        let given = given(&components, &model, 'a', role);
        let description = String::from_utf8(given.description.document.bytes().to_vec()).unwrap();
        let hidden: Vec<String> = model
            .elements()
            .into_iter()
            .map(|(_, _, name)| name)
            .filter(|name| !description.contains(name.as_str()))
            .collect();
        for dataset in &model.datasets {
            let is_hidden = hidden.contains(&dataset_name(dataset.number));
            prop_assert_eq!(is_hidden, !dataset.readers.include(role));
        }
        let answers = answers(&given, &model, limit);
        for (kind, reference, name) in model.elements() {
            let asked = format!("{kind} {reference}");
            let (_, answer) = answers.iter().find(|(other, _)| *other == asked).unwrap();
            prop_assert_eq!(answer.get("refused").is_some(), hidden.contains(&name));
        }
        for (asked, answer) in answers {
            let text = answer.to_string();
            for name in &hidden {
                prop_assert!(!text.contains(name.as_str()), "{} shows {}: {}", asked, name, text);
            }
        }
        let changes = components.catalogs.changes(&given.description, &given.description);
        prop_assert_eq!(changes, Some(Vec::new()));
    }

    // Covers: behavior/discover/values-and-freshness.md#8
    #[test]
    fn dis_1_2_an_element_added_where_the_user_may_not_see_changes_no_answer(
        model in models(),
        limit in 1_u64..8,
        keeper in any::<bool>(),
        place in 0_usize..64,
    ) {
        let role = if keeper { "keeper" } else { "analyst" };
        let (_, components) = discover_support::over_models(Arc::new(NoVersions));
        let more = model.with_hidden(role, place);
        let before = given(&components, &model, 'a', role);
        let after = given(&components, &more, 'b', role);
        let strip = |answers: Vec<(String, Value)>| -> Vec<(String, Value)> {
            let strip = |(asked, answer)| (asked, without_versions(answer));
            answers.into_iter().map(strip).collect()
        };
        // Both are asked for the elements of the smaller model.
        prop_assert_eq!(
            strip(answers(&before, &model, limit)),
            strip(answers(&after, &model, limit))
        );
        let changes = components.catalogs.changes(&before.description, &after.description);
        prop_assert_eq!(changes, Some(Vec::new()));
        // A hidden reference is the same as one that does not exist, in every model.
        let catalog = after.catalog.as_ref();
        for (kind, reference, name) in more.elements() {
            if !name.starts_with("DATASET9") && !name.starts_with("METRIC9") {
                continue;
            }
            let ask = |reference: &str| {
                let asked = json!({"kind": kind, "reference": reference});
                written(catalog.element(None, &body::<ElementBody>(&asked).unwrap()))
            };
            prop_assert_eq!(ask(&reference), ask("absent"));
        }
    }
}
