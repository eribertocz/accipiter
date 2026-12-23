//! DIS-8.2 to DIS-8.4, DIS-2.7: what changed between two descriptions for one user.

#![cfg(test)]

mod common;

use accipiter_catalog::KeptCatalogs;
use accipiter_ports::{Catalogs, ModelDescription};
use common::{ai_context, dataset, description, field, metric, with};
use serde_json::{Value, json};

/// The news from `previous` to `current`, each as `kind change reference < previous_reference`.
fn news(previous: &ModelDescription, current: &ModelDescription) -> Vec<String> {
    let changes = KeptCatalogs::new().changes(previous, current).unwrap();
    let text = |change: &Value, name: &str| change[name].as_str().map(str::to_owned);
    changes
        .iter()
        .map(|change| {
            let change = serde_json::to_value(change).unwrap();
            let names = ["kind", "change", "reference", "previous_reference"];
            let texts = names.iter().filter_map(|name| text(&change, name));
            texts.collect::<Vec<_>>().join(" ")
        })
        .collect()
}

fn metrics(metrics: &[Value]) -> ModelDescription {
    description(&[], metrics, &[])
}

fn identified(reference: &str, id: &str) -> Value {
    with(metric(reference, &[]), json!({"id": id}))
}

// Covers: behavior/discover/catalog.md#12, behavior/discover/values-and-freshness.md#13
#[test]
fn dis_2_7_a_rename_is_known_only_by_its_id() {
    let without = news(
        &metrics(&[metric("OLD", &[])]),
        &metrics(&[metric("NEW", &[])]),
    );
    assert_eq!(without, ["metric added NEW", "metric removed OLD"]);
    let with = news(
        &metrics(&[identified("OLD", "m-1")]),
        &metrics(&[identified("NEW", "m-1")]),
    );
    assert_eq!(with, ["metric renamed NEW OLD"]);
}

// Covers: behavior/discover/values-and-freshness.md#22
#[test]
fn dis_8_3a_the_same_reference_with_another_id_is_another_element() {
    let news = news(
        &metrics(&[identified("LOAD", "m-1")]),
        &metrics(&[identified("LOAD", "m-2")]),
    );
    assert_eq!(news, ["metric removed LOAD", "metric added LOAD"]);
}

#[test]
fn dis_8_3a_two_elements_that_swap_their_references_are_two_renames() {
    let news = news(
        &metrics(&[identified("A", "m-1"), identified("B", "m-2")]),
        &metrics(&[identified("A", "m-2"), identified("B", "m-1")]),
    );
    assert_eq!(news, ["metric renamed A B", "metric renamed B A"]);
}

#[test]
fn dis_8_3a_a_reference_taken_by_a_new_element_after_a_rename() {
    let news = news(
        &metrics(&[identified("A", "m-1")]),
        &metrics(&[metric("A", &[]), identified("B", "m-1")]),
    );
    assert_eq!(news, ["metric added A", "metric renamed B A"]);
}

#[test]
fn dis_8_3a_an_element_that_receives_an_id_changed() {
    let (bare, identified) = (metric("A", &[]), identified("A", "m-1"));
    let there = news(
        &metrics(std::slice::from_ref(&bare)),
        &metrics(std::slice::from_ref(&identified)),
    );
    assert_eq!(there, ["metric changed A"]);
    let back = news(&metrics(&[identified]), &metrics(&[bare]));
    assert_eq!(back, ["metric changed A"]);
}

#[test]
fn dis_8_3a_what_the_description_says_of_an_element_decides_whether_it_changed() {
    let before = metric("ENERGY", &["A"]);
    let nothing: [&str; 0] = [];
    assert_eq!(
        news(
            &metrics(std::slice::from_ref(&before)),
            &metrics(std::slice::from_ref(&before))
        ),
        nothing
    );
    for members in [
        json!({"label": "Energy"}),
        json!({"kind": "derived"}),
        json!({"logical_type": {"kind": "decimal", "precision": 18, "scale": 3}}),
        json!({"reachable_datasets": ["A", "B"]}),
        json!({"business": {"owner": "team"}}),
        json!({"ai_context": ai_context(&json!("note"), "/m/0")}),
    ] {
        let after = with(before.clone(), members);
        let news = news(&metrics(std::slice::from_ref(&before)), &metrics(&[after]));
        assert_eq!(news, ["metric changed ENERGY"]);
    }
}

#[test]
fn dis_8_3a_the_source_of_a_context_and_the_sql_metrics_change_nothing() {
    let zones = |pointer: &str, sql: &[&str]| {
        let context = json!({"ai_context": ai_context(&json!("note"), pointer)});
        let name = with(field("ZONES.NAME"), context.clone());
        let zones = with(dataset("ZONES", &[name]), context);
        description(&[with(zones, json!({"sql_metrics": sql}))], &[], &[])
    };
    let nothing: [&str; 0] = [];
    assert_eq!(
        news(&zones("/d/0", &["A"]), &zones("/d/7", &["B"])),
        nothing
    );
}

#[test]
fn dis_8_3a_a_dataset_does_not_change_with_its_fields_and_the_order_is_fixed() {
    let previous = description(
        &[
            dataset("ZONES", &[field("ZONES.OLD"), field("ZONES.NAME")]),
            dataset("AREAS", &[field("AREAS.NAME")]),
        ],
        &[metric("Z", &[]), metric("A", &[])],
        &[],
    );
    let labelled = with(field("ZONES.NAME"), json!({"label": "Name"}));
    let current = description(
        &[
            dataset("ZONES", &[labelled, field("ZONES.CODE")]),
            dataset("PLACES", &[]),
        ],
        &[metric("B", &[])],
        &[],
    );
    assert_eq!(
        news(&previous, &current),
        [
            "dataset removed AREAS",
            "dataset added PLACES",
            "field removed AREAS.NAME",
            "field added ZONES.CODE",
            "field changed ZONES.NAME",
            "field removed ZONES.OLD",
            "metric removed A",
            "metric added B",
            "metric removed Z",
        ]
    );
}

#[test]
fn dis_8_3_a_description_of_another_form_has_no_news() {
    let good = metrics(&[]);
    let mut bad = good.clone();
    bad.document = accipiter_ports::CompilerDocument::new(b"{}".to_vec());
    let catalogs = KeptCatalogs::new();
    assert_eq!(catalogs.changes(&good, &bad), None);
    assert_eq!(catalogs.changes(&bad, &good), None);
    assert_eq!(catalogs.changes(&good, &good), Some(Vec::new()));
}
