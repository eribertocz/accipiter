//! DIS-4.1 to DIS-4.6: the search over the catalog of a user, its pages and its cursors, with
//! the usage that the replicas count over one work place.

#![cfg(test)]

mod common;
#[path = "../src/usage/tests/doubles.rs"]
#[allow(dead_code, reason = "the searches use a part of the work place")]
mod doubles;

use std::sync::Arc;
use std::time::Duration;

use accipiter_catalog::{KeptCatalogs, SearchLimits, SearchSettings, Usage};
use accipiter_contracts::discover::{DiscoverRejection, SearchAnswer, SearchBody};
use accipiter_ports::{
    CatalogRefusal, CatalogSearch, Catalogs, ModelDescription, TestClock, UsageCounter,
    UserCatalog, UtcTimestamp,
};
use common::{ByColumns, ai_context, body, dataset, description, field, kept_in, metric, with};
use doubles::Shared;
use serde_json::{Value, json};

/// 2027-01-15T12:00:00Z.
const NOON: i128 = 1_800_014_400_000_000_000;
const HOUR: Duration = Duration::from_secs(3_600);

/// The catalog of a user in one replica.
struct Replica {
    catalogs: KeptCatalogs,
    catalog: Arc<dyn UserCatalog>,
}

impl Replica {
    fn new(description: &ModelDescription) -> Self {
        Self::with(SearchSettings::default(), description)
    }

    fn with(search: SearchSettings, description: &ModelDescription) -> Self {
        let catalogs = KeptCatalogs::searched(search, Arc::new(ByColumns));
        let catalog = kept_in(&catalogs, description).unwrap();
        Self { catalogs, catalog }
    }

    fn check(&self, asked: &Value) -> Result<CatalogSearch, DiscoverRejection> {
        self.catalogs.check_search(&body::<SearchBody>(asked))
    }

    fn try_search(&self, languages: &str, asked: &Value) -> Result<SearchAnswer, CatalogRefusal> {
        let search = self.check(asked).unwrap();
        self.catalog.search(Some(languages), &search)
    }

    fn search(&self, languages: &str, asked: &Value) -> Value {
        serde_json::to_value(self.try_search(languages, asked).unwrap()).unwrap()
    }

    /// The reference and the place of each match of `text`.
    fn found(&self, text: &str) -> Vec<(String, String)> {
        let answer = self.search("", &json!({"text": text}));
        let matches = answer["matches"].as_array().unwrap().iter();
        let text = |found: &Value, name: &str| found[name].as_str().unwrap().to_owned();
        matches
            .map(|found| (text(found, "reference"), text(found, "matched_in")))
            .collect()
    }
}

fn references(answer: &Value) -> Vec<&str> {
    let matches = answer["matches"].as_array().unwrap().iter();
    matches
        .map(|found| found["reference"].as_str().unwrap())
        .collect()
}

/// `count` metrics, `M00`, `M01` and so on, all with the label `Energy`.
fn metrics(count: usize) -> ModelDescription {
    let metrics: Vec<Value> = (0..count)
        .map(|number| {
            with(
                metric(&format!("M{number:02}"), &[]),
                json!({"label": "Energy"}),
            )
        })
        .collect();
    description(&[], &metrics, &[])
}

/// A catalog in which each element has its text in one place.
fn every_place() -> ModelDescription {
    let texts = ai_context(
        &json!({"synonyms": ["kilowatts"], "notes": {"more": ["measured hourly", 7, null]}}),
        "/semantic_model/0/metrics/0/ai_context",
    );
    let translations = json!({"translations": {
        "de": {"display_name": "Verbrauch", "description": "Strom", "synonyms": ["Leistung"]}
    }, "owner": "finance"});
    let load = json!({"label": "Demand", "description": "Power of a zone", "id": "load-1",
        "ai_context": texts, "business": translations});
    description(
        &[dataset("ZONES", &[field("ZONES.NAME")])],
        &[with(metric("LOAD", &[]), load)],
        &[],
    )
}

#[test]
fn dis_4_1_dis_4_2b_every_text_of_an_element_is_searched_in_its_place() {
    let replica = Replica::new(&every_place());
    for (text, place) in [
        ("load", "name"),
        ("demand", "name"),
        ("verbrauch", "name"),
        ("kilowatts", "synonym"),
        ("leistung", "synonym"),
        ("power", "description"),
        ("strom", "description"),
        ("hourly", "ai_context"),
        ("load kilowatts", "synonym"),
        ("kilowatts hourly", "ai_context"),
    ] {
        let expected = [("LOAD".to_owned(), place.to_owned())];
        assert_eq!(replica.found(text), expected, "{text}");
    }
}

// Covers: behavior/discover/search.md#19
#[test]
fn dis_4_1_what_is_not_a_text_of_the_element_is_not_searched() {
    let replica = Replica::new(&every_place());
    for text in [
        "model",
        "datasets",
        "synonyms",
        "notes",
        "more",
        "untrusted_model_content",
        "sha256",
        "finance",
        "translations",
        "load-1",
    ] {
        let found = replica.found(text);
        // The words of `load-1` are `load` and `1`: the second is in no text.
        assert_eq!(found, [], "{text}");
    }
}

#[test]
fn dis_4_3_dis_4_5a_datasets_fields_and_metrics_are_searched_and_written_once() {
    let replica = Replica::new(&description(
        &[dataset("LOAD", &[field("LOAD.LOAD")])],
        &[metric("LOAD", &[])],
        &[],
    ));
    let answer = replica.search("", &json!({"text": "load"}));
    let element = |kind: &str, reference: &str| json!({"kind": kind, "reference": reference, "matched_in": "name"});
    let expected = json!([
        element("dataset", "LOAD"),
        element("metric", "LOAD"),
        element("field", "LOAD.LOAD"),
    ]);
    assert_eq!(answer["matches"], expected);
    assert_eq!(answer.as_object().unwrap().len(), 4, "no count is given");
}

#[test]
fn dis_4_5a_a_match_is_written_in_the_language_of_the_answer() {
    let replica = Replica::new(&every_place());
    let asked = json!({"text": "kilowatts"});
    let german = replica.search("de-CH", &asked);
    assert_eq!(german["language"], "de");
    let expected = json!([{"kind": "metric", "reference": "LOAD", "id": "load-1",
        "label": "Verbrauch", "description": "Strom", "matched_in": "synonym"}]);
    assert_eq!(german["matches"], expected);
    let original = replica.search("fr", &asked);
    assert_eq!(original["language"], "und");
    assert_eq!(original["matches"][0]["label"], "Demand");
    assert_eq!(original["matches"][0]["description"], "Power of a zone");
    assert_ne!(original["catalog_version"], german["catalog_version"]);
    assert_eq!(original["model"], german["model"]);
}

// Covers: behavior/discover/search.md#2
#[test]
fn dis_4_2_the_same_search_has_the_same_answer_in_every_replica() {
    let (one, other) = (Replica::new(&metrics(60)), Replica::new(&metrics(60)));
    let asked = json!({"text": "enrgy"});
    let first = one.search("", &asked).to_string();
    assert_eq!(one.search("", &asked).to_string(), first);
    assert_eq!(other.search("", &asked).to_string(), first);
}

#[test]
fn dis_4_5_a_page_has_at_most_its_limit_and_the_pages_together_are_the_matches() {
    let replica = Replica::new(&metrics(60));
    let first = replica.search("", &json!({"text": "energy"}));
    assert_eq!(references(&first).len(), 50);
    let expected: Vec<String> = (0..60).map(|number| format!("M{number:02}")).collect();
    for limit in [1, 7, 20, 50] {
        let mut asked = json!({"text": "energy", "limit": limit});
        let mut found: Vec<String> = Vec::new();
        loop {
            let page = replica.search("", &asked);
            found.extend(references(&page).into_iter().map(str::to_owned));
            let Some(next) = page.get("next_cursor") else {
                break;
            };
            assert_eq!(references(&page).len(), limit);
            asked["cursor"] = next.clone();
        }
        assert_eq!(found, expected, "{limit}");
    }
}

#[test]
fn dis_4_5a_the_text_is_checked_before_the_limit() {
    let replica = Replica::new(&metrics(1));
    let on = |name| Err(DiscoverRejection::on(name));
    let long = "a".repeat(201);
    for (asked, expected) in [
        (
            json!({"text": long, "limit": 0}),
            Err(DiscoverRejection::SearchTooLong),
        ),
        (json!({"text": "--", "limit": 0}), on("text")),
        (json!({"text": "", "cursor": "damaged"}), on("text")),
        (json!({"text": "a", "limit": 0}), on("limit")),
        (json!({"text": "a", "limit": -1}), on("limit")),
        (json!({"text": "a", "limit": 51}), on("limit")),
        (json!({"text": "a", "limit": u64::MAX}), on("limit")),
        (json!({"text": "a", "limit": 1}), Ok(1)),
        (json!({"text": "a"}), Ok(50)),
    ] {
        let checked = replica.check(&asked).map(|search| search.limit);
        assert_eq!(checked, expected, "{asked}");
    }
    let limits = SearchLimits {
        characters: 3,
        page: 2,
        ..SearchLimits::default()
    };
    let search = SearchSettings {
        limits,
        ..SearchSettings::default()
    };
    let replica = Replica::with(search, &metrics(3));
    let long = replica.check(&json!({"text": "abcd"}));
    assert_eq!(long, Err(DiscoverRejection::SearchTooLong));
    let page = replica.search("", &json!({"text": "ene"}));
    assert_eq!(references(&page), ["M00", "M01"]);
}

// Covers: behavior/discover/catalog.md#30
#[test]
fn dis_3_1c_a_text_too_long_comes_before_a_damaged_cursor() {
    let replica = Replica::new(&metrics(3));
    let asked = |text: &str| json!({"text": text, "cursor": "damaged"});
    let long = replica.check(&asked(&"a".repeat(201)));
    assert_eq!(long, Err(DiscoverRejection::SearchTooLong));
    let damaged = replica.try_search("", &asked("energy"));
    assert_eq!(damaged, Err(CatalogRefusal::CursorInvalid));
}

#[test]
fn dis_2_4b_a_cursor_is_only_for_its_text_its_limit_and_its_catalog() {
    let replica = Replica::new(&metrics(5));
    let page = replica.search("", &json!({"text": "energy", "limit": 2}));
    let cursor = page["next_cursor"].as_str().unwrap();
    let asked = |text: &str, limit: usize, cursor: &str| json!({"text": text, "limit": limit, "cursor": cursor});
    let next = replica.search("", &asked("energy", 2, cursor));
    assert_eq!(references(&next), ["M02", "M03"]);
    let mut damaged = cursor.to_owned().into_bytes();
    damaged[5] = if damaged[5] == b'A' { b'B' } else { b'A' };
    let damaged = String::from_utf8(damaged).unwrap();
    for other in [
        asked("Energy", 2, cursor),
        asked("energy", 3, cursor),
        asked("energy", 2, &damaged),
        asked("energy", 2, cursor.get(4..).unwrap()),
        asked("energy", 2, ""),
    ] {
        let refused = replica.try_search("", &other);
        assert_eq!(refused, Err(CatalogRefusal::CursorInvalid), "{other}");
    }
    let more = Replica::new(&every_place());
    let page = more.try_search("", &asked("energy", 2, cursor));
    assert_eq!(page, Err(CatalogRefusal::CursorInvalid));
}

/// A replica over the work place `work`, and the usage it counts.
fn counting(work: &Shared, clock: &Arc<TestClock>, name: &str) -> (Arc<Usage<Shared>>, Replica) {
    let injected = Arc::clone(clock) as _;
    let usage = Arc::new(Usage::new(work.clone(), injected, name.to_owned()));
    let search = SearchSettings {
        usage: Arc::clone(&usage) as _,
        limits: SearchLimits::default(),
    };
    (usage, Replica::with(search, &metrics(4)))
}

fn use_of(usage: &Usage<Shared>, metric: &str, times: usize) {
    for _ in 0..times {
        usage.count(&[metric.to_owned()], &[]);
    }
}

/// The page of two matches of `energy` that `cursor` names, or the first.
fn two(cursor: Option<&Value>) -> Value {
    let mut asked = json!({"text": "energy", "limit": 2});
    if let Some(cursor) = cursor {
        asked["cursor"] = cursor.clone();
    }
    asked
}

// Covers: behavior/discover/search.md#10
#[tokio::test]
async fn dis_4_4b_the_second_page_keeps_the_order_although_a_new_day_began() {
    let work = Shared::default();
    let clock = Arc::new(TestClock::new(UtcTimestamp::from_unix_nanoseconds(NOON)));
    let (usage, replica) = counting(&work, &clock, "a");
    use_of(&usage, "M03", 3);
    use_of(&usage, "M02", 2);
    clock.advance(HOUR * 13);
    usage.advance().await;
    let first = replica.search("", &two(None));
    assert_eq!(references(&first), ["M03", "M02"]);
    // The next day the least used is the most used.
    use_of(&usage, "M00", 9);
    clock.advance(HOUR * 24);
    usage.advance().await;
    let today = replica.search("", &two(None));
    assert_eq!(references(&today), ["M00", "M03"]);
    let second = replica.search("", &two(first.get("next_cursor")));
    assert_eq!(references(&second), ["M00", "M01"]);
}

// Covers: behavior/discover/search.md#20
#[tokio::test]
async fn dis_4_4b_a_replica_with_another_table_refuses_the_cursor() {
    let clock = Arc::new(TestClock::new(UtcTimestamp::from_unix_nanoseconds(NOON)));
    let work = Shared::default();
    let (usage, replica) = counting(&work, &clock, "a");
    let (late, other) = counting(&work, &clock, "b");
    use_of(&usage, "M03", 3);
    clock.advance(HOUR * 13);
    usage.advance().await;
    let first = replica.search("", &two(None));
    let asked = two(first.get("next_cursor"));
    let refused = other.try_search("", &asked);
    assert_eq!(refused, Err(CatalogRefusal::CursorInvalid));
    late.advance().await;
    assert_eq!(other.search("", &asked), replica.search("", &asked));
}

#[test]
fn dis_4_simultaneous_searches_answer_as_one_at_a_time() {
    let texts = ["energy", "m0", "enrgy", "m1 energy", "absent"];
    let asked = |number: usize| json!({"text": texts[number % texts.len()], "limit": 7});
    let alone = Replica::new(&metrics(60));
    let expected: Vec<Value> = (0..64).map(|n| alone.search("", &asked(n))).collect();
    let shared = Replica::new(&metrics(60));
    // The first of them makes what every one reads.
    let answers: Vec<Value> = std::thread::scope(|scope| {
        let search = |number| {
            scope.spawn({
                let shared = &shared;
                move || shared.search("", &asked(number))
            })
        };
        let running: Vec<_> = (0..64).map(search).collect();
        running.into_iter().map(|one| one.join().unwrap()).collect()
    });
    assert_eq!(answers, expected);
}

#[test]
fn dis_4_6_a_checked_search_does_not_show_its_text() {
    let replica = Replica::new(&metrics(1));
    let search = replica.check(&json!({"text": "marker"})).unwrap();
    assert_eq!(format!("{search:?}"), "CatalogSearch(..)");
    let asked = body::<SearchBody>(&json!({"text": "marker"}));
    assert_eq!(format!("{asked:?}"), "SearchBody(..)");
}
