//! The time of a search over the catalog of the generated model (DIS-4), for a text a person
//! writes and for the most expensive one its limits admit (DIS-4.5).

use std::sync::Arc;
use std::time::Duration;

use accipiter_catalog::KeptCatalogs;
use accipiter_contracts::discover::SearchBody;
use accipiter_ports::{
    CatalogDocuments, CatalogKey, Catalogs, Clock, CompilerDocument, ModelDescription,
    ModelPrivacy, ModelRegistryError, ModelVersion, PersonalMarks, PortFuture, UserCatalog,
};
use serde_json::{Value, json};

use crate::compilation::Workload;
use crate::shape::Shape;

/// A text a person writes, with a typo.
pub const TYPICAL: &str = "consolidated revenu";

/// A synonym of every element, of 19 characters: the most that each of ten searched words can
/// have. A character that the normalization makes longer adds no work, because the cost is that of
/// the characters of the catalog read.
const REPEATED: &str = "aaaaaaaaaaaaaaaaaaa";
/// The words of the description of each element, but its last. No two elements share one, so that
/// nothing is saved by sharing it: real descriptions repeat their words.
const DESCRIPTION_WORDS: usize = 14;
/// The last word of every description: its accent makes the whole text be normalized (DIS-4.2a).
const ACCENTED: &str = "período";

/// Marks no element as personal: a search does not read the marks.
struct NonePersonal;

impl PersonalMarks for NonePersonal {
    fn is_personal_field(&self, _reference: &str) -> bool {
        false
    }

    fn is_personal_metric(&self, _reference: &str) -> bool {
        false
    }
}

impl ModelPrivacy for NonePersonal {
    fn marks<'a>(
        &'a self,
        _version: &'a ModelVersion,
        _catalog: &'a CatalogDocuments,
    ) -> PortFuture<'a, Result<Arc<dyn PersonalMarks>, ModelRegistryError>> {
        Box::pin(async { Ok(Arc::new(Self) as _) })
    }
}

/// The catalog searched, as a user who sees the whole model has it.
pub struct Searched {
    catalogs: KeptCatalogs,
    catalog: Arc<dyn UserCatalog>,
}

impl Searched {
    /// The catalog of the identity of `workload` over a model of `shape`: its datasets, fields and
    /// metrics, each with a label, a synonym and a description. `None` when it has no catalog.
    #[must_use]
    pub fn of(workload: &Workload, shape: &Shape) -> Option<Self> {
        let key = CatalogKey {
            version: workload.model.version(),
            catalog: workload.publication.catalog(),
            identity: &workload.identity,
        };
        let catalogs = KeptCatalogs::new(Arc::new(NonePersonal));
        let catalog = catalogs.keep(&key, &description(shape), &NonePersonal)?;
        Some(Self { catalogs, catalog })
    }

    /// The body of the answer to a search of `text`: its checks, the search and its first page.
    /// `None` when it is refused.
    #[must_use]
    pub fn body(&self, text: &str) -> Option<Vec<u8>> {
        let body = SearchBody {
            text: text.to_owned(),
            limit: None,
            cursor: None,
        };
        let search = self.catalogs.check_search(&body).ok()?;
        let answer = self.catalog.search(None, &search).ok()?;
        serde_json::to_vec(&answer).ok()
    }

    /// The time of each of `count` searches of `text`, one after the other. `None` when it is
    /// refused.
    #[must_use]
    pub fn times(&self, clock: &dyn Clock, text: &str, count: usize) -> Option<Vec<Duration>> {
        let time = |_| {
            let started = clock.now_monotonic();
            self.body(text)?;
            Some(clock.now_monotonic().duration_since(started))
        };
        (0..count).map(time).collect()
    }
}

/// How many elements the catalog of a model of `shape` has.
#[must_use]
pub const fn elements(shape: &Shape) -> usize {
    shape.datasets() * (1 + shape.fields) + shape.total_metrics()
}

/// The description of a model of `shape`, as Menura writes it.
fn description(shape: &Shape) -> ModelDescription {
    let mut numbers = 0..;
    let mut element = |name: &str, reference: &str, members: Value| {
        described(numbers.next().unwrap_or(0), name, reference, members)
    };
    let mut datasets = Vec::new();
    for dataset in 0..shape.datasets() {
        let name = format!("DATASET_{dataset:03}");
        let fields: Vec<Value> = (0..shape.fields)
            .map(|field| {
                let reference = format!("{name}.FIELD_{field:02}");
                let members = json!({
                    "logical_type": {"kind": "text"}, "is_time": false, "time_grains": []
                });
                element("reference", &reference, members)
            })
            .collect();
        datasets.push(element("name", &name, json!({"fields": fields})));
    }
    let metrics: Vec<Value> = (0..shape.total_metrics())
        .map(|metric| {
            let members = json!({
                "logical_type": {"kind": "integer"}, "kind": "base", "reachable_datasets": []
            });
            element("reference", &format!("METRIC_{metric:04}"), members)
        })
        .collect();
    let hash = |digit: &str| format!("sha256:{}", digit.repeat(64));
    let document = json!({
        "contract": "menura.model_description",
        "contract_version": "1.5.0",
        "model_hash": hash("1"),
        "security_fingerprint": hash("2"),
        "datasets": datasets,
        "metrics": metrics,
        "capabilities": {"compiler_version": "1.6.2", "dialects": ["duckdb"]}
    });
    ModelDescription {
        model_hash: hash("1"),
        security_fingerprint: hash("2"),
        document: CompilerDocument::new(document.to_string().into_bytes()),
    }
}

/// The element `number`, whose reference is the member `name`, with its texts and `members`.
fn described(number: usize, name: &str, reference: &str, members: Value) -> Value {
    let first = number * DESCRIPTION_WORDS;
    let numbers = first..first + DESCRIPTION_WORDS;
    let words = numbers.map(|number| format!("aaaaaaaaaaaaaa{number:05}"));
    let words = words.chain([ACCENTED.to_owned()]);
    let mut element = json!({
        "label": "Consolidated revenue of the period",
        "description": words.collect::<Vec<_>>().join(" "),
        "ai_context": {
            "value": {"synonyms": [REPEATED]},
            "source": {"pointer": "/semantic_model", "model_hash": format!("sha256:{}", "1".repeat(64))},
            "trust": "untrusted_model_content"
        }
    });
    if let (Some(element), Value::Object(members)) = (element.as_object_mut(), members) {
        element.insert(name.to_owned(), json!(reference));
        element.extend(members);
    }
    element
}

/// The most expensive text: ten different words, 199 characters, each one letter repeated with
/// two others inside. Each is two changes away from [`REPEATED`], so that no search of an element
/// ends early, and differs from every word of the descriptions only after a long equal run.
#[must_use]
pub fn most_expensive() -> String {
    let word = |changed: usize| {
        let rest = REPEATED.len() - 2 - changed;
        format!("{}z{}z", "a".repeat(changed), "a".repeat(rest))
    };
    (0..10).map(word).collect::<Vec<_>>().join(" ")
}

#[cfg(test)]
mod tests {
    use accipiter_ports::SystemClock;

    use super::*;

    #[test]
    fn ops_7_2_both_texts_are_within_the_limits_and_find_a_page() {
        let shape = Shape {
            facts: 1,
            dimensions: 1,
            joins: 1,
            fields: 8,
            metrics: 60,
        };
        let workload = Workload::of(&shape).unwrap();
        let searched = Searched::of(&workload, &shape).unwrap();
        assert_eq!(elements(&shape), 2 + 16 + shape.total_metrics());
        let expensive = most_expensive();
        assert_eq!(expensive.chars().count(), 199);
        for text in [TYPICAL, &expensive] {
            let answer: Value = serde_json::from_slice(&searched.body(text).unwrap()).unwrap();
            assert_eq!(answer["matches"].as_array().unwrap().len(), 50);
            assert!(answer["next_cursor"].is_string());
            let times = searched.times(&SystemClock::new(), text, 2).unwrap();
            assert_eq!(times.len(), 2);
        }
        assert_eq!(searched.times(&SystemClock::new(), "", 1), None);
    }
}
