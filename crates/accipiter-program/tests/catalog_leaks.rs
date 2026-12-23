//! Nothing that a user may not see reaches them through the functions over the catalog: a
//! property test over generated models, roles and requests, with Menura's real `describe` and
//! the components the program wires (DIS-1.1 to DIS-1.3a).

#![cfg(test)]

mod catalog_leaks_support;
mod discover_support;

use std::collections::BTreeSet;
use std::sync::Arc;

use accipiter_contracts::discover::{CombinableBody, DiscoverBody, DiscoverRejection, ElementBody};
use accipiter_contracts::stage_one::RequestSizeLimit;
use accipiter_core::DiscoverComponents;
use accipiter_ports::{
    ActiveModel, CatalogKey, CatalogPage, CatalogPageRequest, CatalogRefusal, CatalogView,
    DescribeAnswer, DescribeRequest, DescribedModel, Identity, IssuerId, KnownVersions, Lane,
    ModelDescription, ModelRegistryError, ModelVersion, ModelVersions, PageLimit, PortFuture,
    Subject, UserCatalog, UserType, UtcTimestamp,
};
use catalog_leaks_support::{Readers, TestDataset, TestModel, dataset_name, models, own_tag};
use proptest::prelude::*;
use serde_json::{Value, json};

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
    let answer = DescribeAnswer::Described(description.clone());
    let catalog = components
        .catalogs
        .catalog(key, Box::pin(async { Ok(answer) }));
    let catalog = runtime.block_on(catalog).unwrap().unwrap();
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

/// Every page of the catalog in both views, in pages of `limit`, for `languages`.
fn pages(catalog: &dyn UserCatalog, languages: &str, limit: u64) -> Vec<Value> {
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
            let CatalogPage::Page(page) = catalog.page(Some(languages), &request).unwrap() else {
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

/// The languages to ask in: none, one that many elements have, and those that one element of
/// `model` alone has, authorized or not.
fn languages(model: &TestModel) -> Vec<String> {
    let own = model
        .elements()
        .into_iter()
        .map(|(_, _, name)| own_tag(&name));
    let shared = ["", "de", "zz, de;q=0.5"].map(str::to_owned);
    shared.into_iter().chain(own).collect()
}

/// What the user of `given` receives when they ask for everything `model` has, authorized or
/// not, for `languages`: every page, every element, and what combines with every metric and
/// pair of metrics. Each has its `language`, which the door sends as `Content-Language`.
fn answers(given: &Given, model: &TestModel, languages: &str, limit: u64) -> Vec<(String, Value)> {
    let catalog = given.catalog.as_ref();
    let mut answers: Vec<(String, Value)> = pages(catalog, languages, limit)
        .into_iter()
        .enumerate()
        .map(|(number, page)| (format!("page {number}"), page))
        .collect();
    let elements = model.elements();
    for (kind, reference, _) in &elements {
        let asked: ElementBody = body(&json!({"kind": kind, "reference": reference})).unwrap();
        let answer = written(catalog.element(Some(languages), &asked));
        answers.push((format!("{kind} {reference}"), answer));
    }
    let metrics = elements.iter().filter(|(kind, _, _)| *kind == "metric");
    let metrics: Vec<&String> = metrics.map(|(_, reference, _)| reference).collect();
    for (index, first) in metrics.iter().enumerate() {
        for second in &metrics[index..] {
            let mut asked = vec![first, second];
            asked.dedup();
            let asked: CombinableBody = body(&json!({"metrics": asked})).unwrap();
            let answer = written(catalog.combinable(Some(languages), &asked));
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
        answers(&given, &model, "de", 1)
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
        for languages in languages(&model) {
            let answers = answers(&given, &model, &languages, limit);
            for (kind, reference, name) in model.elements() {
                let asked = format!("{kind} {reference}");
                let (_, answer) = answers.iter().find(|(other, _)| *other == asked).unwrap();
                prop_assert_eq!(answer.get("refused").is_some(), hidden.contains(&name));
                if languages == own_tag(&name) {
                    let used = if hidden.contains(&name) { "und" } else { &languages };
                    prop_assert_eq!(&answers[0].1["language"], used);
                }
            }
            for (asked, answer) in answers {
                let text = answer.to_string();
                for name in &hidden {
                    for shown in [name, &own_tag(name)] {
                        prop_assert!(!text.contains(shown), "{asked} shows {shown}: {text}");
                    }
                }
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
        // Both are asked for the elements of the smaller model, in the languages of the larger:
        // `language`, the marks and the texts are compared too.
        for languages in languages(&more) {
            prop_assert_eq!(
                strip(answers(&before, &model, &languages, limit)),
                strip(answers(&after, &model, &languages, limit))
            );
        }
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
