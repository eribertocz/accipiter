//! DIS-1.3, DIS-2.4, DIS-3.1 to DIS-3.3, DIS-10.1a: one element, and what can be combined.

#![cfg(test)]

mod common;

use accipiter_contracts::discover::Element;
use accipiter_ports::{CatalogRefusal, CatalogView};
use common::{
    ai_context, combinable_body, dataset, description, element_body, field, made, made_with,
    metric, page, request, translated, whole, with,
};
use serde_json::{Value, json};

#[test]
fn dis_3_1_an_element_is_as_the_catalog_writes_it() {
    let german = json!({"business": translated(json!({"de": ["Tag", null]}))});
    let day = with(field("ORDERS.DAY"), json!({"label": "Day"}));
    let datasets = [
        dataset("ZONES", &[field("ZONES.NAME")]),
        dataset("ORDERS", &[field("ORDERS.ID"), with(day, german)]),
    ];
    let catalog = made(&description(
        &datasets,
        &[metric("ENERGY", &["ORDERS"])],
        &[],
    ));
    for languages in ["", "de"] {
        let whole = whole(&*catalog, languages);
        let orders = &whole.datasets[1];
        let expected = [
            ("dataset", "ORDERS", Element::Dataset(orders.clone())),
            (
                "field",
                "ORDERS.DAY",
                Element::Field(orders.fields.as_ref().unwrap()[1].clone()),
            ),
            (
                "metric",
                "ENERGY",
                Element::Metric(whole.metrics[0].clone()),
            ),
        ];
        for (kind, reference, element) in expected {
            let body = element_body(kind, reference);
            let answer = catalog.element(Some(languages), &body).unwrap();
            assert_eq!(answer.element, element, "{languages} {reference}");
            assert_eq!(answer.kind, body.kind);
            assert_eq!(answer.catalog_version, whole.catalog_version);
            assert_eq!(answer.language, whole.language);
            assert_eq!(answer.model, whole.model);
        }
    }
}

/// The list says what there is, and each element it names, asked for alone, is the one of the
/// complete catalog: the parts give the same as the whole.
#[test]
fn dis_2_4_the_list_and_each_of_its_elements_are_the_complete_catalog() {
    let datasets = [
        dataset("ORDERS", &[field("ORDERS.ID"), field("ORDERS.DAY")]),
        dataset("ZONES", &[field("ZONES.NAME")]),
    ];
    let metrics = [metric("ENERGY", &["ORDERS"]), metric("LOAD", &[])];
    let catalog = made(&description(&datasets, &metrics, &[]));
    let list = page(&*catalog, "", &request(CatalogView::List, 9, None));
    let list = serde_json::to_value(&list).unwrap();
    let part = |kind: &str, entry: &Value| {
        let body = element_body(kind, entry["reference"].as_str().unwrap());
        serde_json::to_value(catalog.element(None, &body).unwrap().element).unwrap()
    };
    let parts = |kind: &str, entries: &Value| -> Vec<Value> {
        let entries = entries.as_array().unwrap().iter();
        entries.map(|entry| part(kind, entry)).collect()
    };
    let complete = serde_json::to_value(whole(&*catalog, "")).unwrap();
    assert_eq!(
        json!(parts("dataset", &list["datasets"])),
        complete["datasets"]
    );
    assert_eq!(
        json!(parts("metric", &list["metrics"])),
        complete["metrics"]
    );
}

// Covers: behavior/discover/catalog.md#4
#[test]
fn dis_1_3_a_reference_that_is_not_in_the_catalog_is_not_found_byte_for_byte() {
    let datasets = [dataset("ZONES", &[field("ZONES.NAME")])];
    let catalog = made(&description(&datasets, &[metric("ENERGY", &[])], &[]));
    for (kind, reference) in [
        ("dataset", "zones"),
        ("dataset", "ZONES.NAME"),
        ("field", "ZONES"),
        ("field", "NAME"),
        ("metric", "ENERGY "),
        ("metric", "SECRET"),
    ] {
        let answer = catalog.element(None, &element_body(kind, reference));
        let refusal = CatalogRefusal::NotFound { location: None };
        assert_eq!(answer, Err(refusal), "{kind} {reference}");
    }
}

/// A request is not interpreted: only a reference finds an element, not its texts.
#[test]
fn dis_1_4_the_texts_of_an_element_do_not_find_it() {
    let texts = json!({"id": "m-1", "label": "Energy", "description": "Energy sold"});
    let catalog = made(&description(
        &[],
        &[with(metric("ENERGY", &[]), texts)],
        &[],
    ));
    assert!(
        catalog
            .element(None, &element_body("metric", "ENERGY"))
            .is_ok()
    );
    for text in ["Energy", "Energy sold", "m-1", "the energy sold in May"] {
        let answer = catalog.element(None, &element_body("metric", text));
        let refusal = CatalogRefusal::NotFound { location: None };
        assert_eq!(answer, Err(refusal), "{text}");
    }
}

// Covers: behavior/discover/catalog.md#26
#[test]
fn dis_10_1a_the_place_of_an_element_in_the_model_never_leaves() {
    let context = |pointer| json!({"ai_context": ai_context(&json!("A note"), pointer)});
    let element = |pointer| {
        let name = with(field("ZONES.NAME"), context(pointer));
        let catalog = made(&description(&[dataset("ZONES", &[name])], &[], &[]));
        let answer = catalog.element(None, &element_body("field", "ZONES.NAME"));
        serde_json::to_string(&answer.unwrap().element).unwrap()
    };
    let before = element("/datasets/0/fields/0");
    assert_eq!(before, element("/datasets/0/fields/1"));
    let written: Value = serde_json::from_str(&before).unwrap();
    assert_eq!(
        written["ai_context"],
        json!({"value": "A note", "trust": "untrusted_model_content"})
    );
}

fn references(answer: &accipiter_contracts::discover::CombinableAnswer) -> Vec<&str> {
    let datasets = answer.datasets.iter();
    datasets
        .map(|dataset| dataset.described.reference.as_str())
        .collect()
}

// Covers: behavior/discover/catalog.md#10, behavior/discover/catalog.md#16
#[test]
fn dis_3_2_the_datasets_every_metric_reaches_with_their_fields() {
    let datasets = ["C", "B", "A"].map(|name| dataset(name, &[field(&format!("{name}.F"))]));
    let metrics = [
        metric("LEFT", &["A", "B"]),
        metric("RIGHT", &["B", "C"]),
        metric("NONE", &[]),
    ];
    let catalog = made(&description(&datasets, &metrics, &[]));
    let whole = whole(&*catalog, "");
    let combinable =
        |metrics: &[&str]| catalog.combinable(None, &combinable_body(metrics)).unwrap();
    let left = combinable(&["LEFT"]);
    assert_eq!(references(&left), ["B", "A"], "in the order of the catalog");
    assert_eq!(left.datasets, whole.datasets[1..]);
    assert_eq!(left.catalog_version, whole.catalog_version);
    assert_eq!(references(&combinable(&["LEFT", "RIGHT"])), ["B"]);
    let none: [&str; 0] = [];
    assert_eq!(references(&combinable(&["NONE", "LEFT"])), none);
}

#[test]
fn dis_3_2a_the_first_reference_that_is_not_a_metric_answers_with_its_place() {
    let datasets = [dataset("ZONES", &[])];
    let catalog = made(&description(
        &datasets,
        &[metric("ENERGY", &["ZONES"])],
        &[],
    ));
    for (metrics, location) in [
        (&["SECRET"][..], "/metrics/0"),
        (&["ENERGY", "ZONES", "SECRET"], "/metrics/1"),
    ] {
        let answer = catalog.combinable(None, &combinable_body(metrics));
        let location = Some(location.to_owned());
        assert_eq!(answer, Err(CatalogRefusal::NotFound { location }));
    }
}

fn path(from: &str, to: &str) -> Value {
    json!({"from": from, "to": to, "paths": [[from, "X", to], [from, "Y", to]]})
}

// Covers: behavior/discover/catalog.md#11
#[test]
fn dis_3_3_an_ambiguous_path_between_two_of_them_comes_with_its_witnesses() {
    let datasets = ["A", "B", "C"].map(|name| dataset(name, &[]));
    let metrics = [metric("BOTH", &["A", "B"]), metric("ONE", &["A"])];
    let paths = [
        path("A", "B"),
        path("A", "C"),
        path("B", "A"),
        path("C", "A"),
    ];
    let catalog = made(&description(&datasets, &metrics, &paths));
    let answer = catalog
        .combinable(None, &combinable_body(&["BOTH"]))
        .unwrap();
    let written = serde_json::to_value(&answer).unwrap();
    assert_eq!(
        written["ambiguous_paths"],
        json!([path("A", "B"), path("B", "A")])
    );
    assert_eq!(written["more_ambiguous_paths"], json!(false));
    let answer = catalog
        .combinable(None, &combinable_body(&["BOTH", "ONE"]))
        .unwrap();
    assert_eq!(answer.ambiguous_paths, []);
}

#[test]
fn dis_3_2a_at_most_a_hundred_ambiguous_paths_and_whether_there_are_more() {
    let names: Vec<String> = (0..12).map(|n| format!("D{n:02}")).collect();
    let datasets: Vec<Value> = names.iter().map(|name| dataset(name, &[])).collect();
    let mut paths = Vec::new();
    for from in &names {
        let others = names.iter().filter(|to| *to != from);
        paths.extend(others.map(|to| path(from, to)));
    }
    let reachable: Vec<&str> = names.iter().map(String::as_str).collect();
    for (count, given, more) in [(100, 100, false), (101, 100, true), (132, 100, true)] {
        let metrics = [metric("ALL", &reachable)];
        let catalog = made(&description(&datasets, &metrics, &paths[..count]));
        let answer = catalog
            .combinable(None, &combinable_body(&["ALL"]))
            .unwrap();
        assert_eq!(answer.ambiguous_paths.len(), given);
        assert_eq!(answer.more_ambiguous_paths, more, "{count}");
        assert_eq!(
            serde_json::to_value(&answer.ambiguous_paths[99]).unwrap(),
            paths[99]
        );
    }
}

#[test]
fn dis_1_5a_every_function_that_describes_an_element_gives_its_mark() {
    let datasets = [
        dataset("ORDERS", &[field("ORDERS.ID"), field("ORDERS.EMAIL")]),
        dataset("ZONES", &[field("ZONES.NAME")]),
    ];
    let metrics = [metric("BUYERS", &["ORDERS"]), metric("ENERGY", &["ORDERS"])];
    let personal = [("ORDERS", "EMAIL"), ("METRICS", "BUYERS")];
    let catalog = made_with(&description(&datasets, &metrics, &[]), &personal);
    let written = serde_json::to_value(whole(&*catalog, "")).unwrap();
    let marks = |elements: &Value| -> Vec<Value> {
        let elements = elements.as_array().unwrap().iter();
        elements
            .map(|element| element["personal"].clone())
            .collect()
    };
    assert_eq!(marks(&written["datasets"][0]["fields"]), [false, true]);
    assert_eq!(marks(&written["datasets"][1]["fields"]), [false]);
    assert_eq!(marks(&written["metrics"]), [true, false]);
    assert_eq!(written["datasets"][0].get("personal"), None);
    for (kind, reference, personal) in [
        ("field", "ORDERS.ID", false),
        ("field", "ORDERS.EMAIL", true),
        ("metric", "BUYERS", true),
        ("metric", "ENERGY", false),
    ] {
        let answer = catalog.element(None, &element_body(kind, reference));
        let element = serde_json::to_value(answer.unwrap().element).unwrap();
        assert_eq!(element["personal"], personal, "{reference}");
    }
    let combinable = catalog.combinable(None, &combinable_body(&["ENERGY"]));
    let combinable = serde_json::to_value(combinable.unwrap()).unwrap();
    assert_eq!(combinable["datasets"][0], written["datasets"][0]);
}

/// The mark hides nothing: apart from it and from the version, the catalog is the same.
#[test]
fn dis_1_5a_the_mark_hides_no_element() {
    let datasets = [dataset("ZONES", &[field("ZONES.NAME")])];
    let described = description(&datasets, &[metric("ENERGY", &["ZONES"])], &[]);
    let unmarked = |personal: &[(&str, &str)]| {
        let mut catalog = whole(&*made_with(&described, personal), "");
        catalog.catalog_version = whole(&*made(&described), "").catalog_version;
        for field in catalog.datasets[0].fields.iter_mut().flatten() {
            assert!(field.personal.take().is_some());
        }
        assert!(catalog.metrics[0].personal.take().is_some());
        catalog
    };
    let all = [("ZONES", "NAME"), ("METRICS", "ENERGY")];
    assert_eq!(unmarked(&all), unmarked(&[]));
}
