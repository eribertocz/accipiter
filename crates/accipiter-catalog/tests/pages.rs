//! DIS-2.1 to DIS-2.4b, DIS-10.1, DIS-10.2a: the pages of a catalog, its version, its cursors
//! and its languages.

#![cfg(test)]

mod common;

use accipiter_contracts::canonical::to_canonical_json;
use accipiter_contracts::documents::catalog::Catalog;
use accipiter_ports::{
    CatalogPage, CatalogRefusal, CatalogView, KnownVersions, ModelDescription, UserCatalog,
};
use common::{
    ai_context, dataset, described, description, field, made, made_with, metric, page, request,
    translated, try_made, whole, with,
};
use proptest::prelude::*;
use serde_json::{Value, json};

fn two_datasets_and_three_metrics() -> ModelDescription {
    description(
        &[
            dataset("ORDERS", &[field("ORDERS.ID"), field("ORDERS.DAY")]),
            dataset("ZONES", &[field("ZONES.NAME")]),
        ],
        &[
            metric("ENERGY", &["ORDERS"]),
            metric("LOAD", &[]),
            metric("PRICE", &["ZONES"]),
        ],
        &[],
    )
}

/// Every page of `limit` elements, from the first to the last.
fn pages(catalog: &dyn UserCatalog, view: CatalogView, limit: u64) -> Vec<Catalog> {
    let mut pages = vec![page(catalog, "", &request(view, limit, None))];
    while let Some(cursor) = &pages.last().unwrap().next_cursor {
        let next = request(view, limit, Some(cursor.as_str().to_owned()));
        pages.push(page(catalog, "", &next));
    }
    pages
}

/// The pages as one catalog.
fn joined(pages: Vec<Catalog>) -> Catalog {
    let mut pages = pages.into_iter();
    let mut whole = pages.next().unwrap();
    for page in pages {
        whole.datasets.extend(page.datasets);
        whole.metrics.extend(page.metrics);
    }
    whole.next_cursor = None;
    whole
}

// Covers: behavior/discover/catalog.md#13
#[test]
fn dis_2_4a_the_pages_together_are_the_catalog() {
    let catalog = made(&two_datasets_and_three_metrics());
    let two = pages(&*catalog, CatalogView::Full, 2);
    let sizes: Vec<_> = two
        .iter()
        .map(|page| (page.datasets.len(), page.metrics.len()))
        .collect();
    assert_eq!(sizes, [(2, 0), (0, 2), (0, 1)]);
    let whole = whole(&*catalog, "");
    assert_eq!(whole.next_cursor, None);
    for view in [CatalogView::Full, CatalogView::List] {
        let whole = page(&*catalog, "", &request(view, 500, None));
        for limit in 1..=5 {
            assert_eq!(joined(pages(&*catalog, view, limit)), whole, "{limit}");
        }
    }
}

// Covers: behavior/discover/catalog.md#9
#[test]
fn dis_2_4_a_thousand_metrics_come_in_pages_of_a_hundred_by_default() {
    let metrics: Vec<Value> = (0..1000)
        .map(|n| metric(&format!("METRIC_{n:04}"), &[]))
        .collect();
    let catalog = made(&description(&[], &metrics, &[]));
    let first = request(CatalogView::Full, 100, None);
    assert_eq!(accipiter_ports::PageLimit::default(), first.limit);
    let pages = pages(&*catalog, CatalogView::Full, 100);
    assert_eq!(pages.len(), 10);
    assert!(pages.iter().all(|page| page.metrics.len() == 100));
    assert_eq!(joined(pages).metrics.len(), 1000);
}

#[test]
fn dis_2_4a_an_empty_catalog_has_both_lists_and_no_cursor() {
    let catalog = whole(&*made(&description(&[], &[], &[])), "");
    let written = serde_json::to_value(&catalog).unwrap();
    assert_eq!(written["datasets"], json!([]));
    assert_eq!(written["metrics"], json!([]));
    assert_eq!(written.get("next_cursor"), None);
}

// Covers: behavior/discover/catalog.md#19
#[test]
fn dis_2_4a_the_list_has_only_the_reference_the_id_the_label_and_the_kind() {
    let texts = json!({"id": "d-1", "label": "Orders", "description": "All orders"});
    let detail = json!({"ai_context": ai_context(&json!({"synonyms": ["x"]}), "/a"),
        "business": {"owner": "team"}});
    let datasets = [with(
        with(dataset("ORDERS", &[field("ORDERS.ID")]), texts),
        detail.clone(),
    )];
    let metrics = [with(metric("ENERGY", &["ORDERS"]), detail)];
    let catalog = made(&description(&datasets, &metrics, &[]));
    let list = page(&*catalog, "", &request(CatalogView::List, 9, None));
    let written = serde_json::to_value(&list).unwrap();
    assert_eq!(
        written["datasets"],
        json!([{"reference": "ORDERS", "id": "d-1", "label": "Orders"}])
    );
    assert_eq!(
        written["metrics"],
        json!([{"reference": "ENERGY", "kind": "base"}])
    );
}

/// The members of `element` that a catalog of the original language delivers without change.
fn delivered(element: &Value) -> Value {
    let mut element = element.clone();
    let members = element.as_object_mut().unwrap();
    members.remove("sql_metrics");
    if members.contains_key("logical_type") {
        // A field or a metric, whose mark these catalogs calculate as `false` (DIS-1.5a).
        members.insert("personal".to_owned(), json!(false));
    }
    for (menura, accipiter) in [
        ("name", "reference"),
        ("logical_type", "type"),
        ("time_grains", "grains"),
    ] {
        if let Some(value) = members.remove(menura) {
            members.insert(accipiter.to_owned(), value);
        }
    }
    if let Some(context) = members.get_mut("ai_context") {
        context.as_object_mut().unwrap().remove("source").unwrap();
    }
    if let Some(fields) = members.get_mut("fields") {
        let fields = fields.as_array_mut().unwrap();
        *fields = fields.iter().map(delivered).collect();
    }
    element
}

#[test]
fn dis_1_5_dis_10_1_every_member_of_the_description_passes_without_change() {
    let texts = json!({"id": "x-1", "label": "Label", "description": "Description"});
    let context = json!({"synonyms": ["load", "demand"], "examples": [1.5, null, {"a": []}]});
    let business = json!({"business": {
        "unit": {"currency": "BOB"},
        "owner": "team",
        "certification": {"status": "certified", "date": "2026-11-28", "authority": "board"},
        "translations": {"es": {"display_name": "Etiqueta", "synonyms": ["carga"]}}
    }});
    let full = |element: Value, pointer: &str| {
        let context = json!({"ai_context": ai_context(&context, pointer)});
        with(
            with(with(element, texts.clone()), business.clone()),
            context,
        )
    };
    let time = with(
        field("ORDERS.DAY"),
        json!({"logical_type": {"kind": "timestamp", "precision": 6},
            "is_time": true, "time_grains": ["day", "month"]}),
    );
    let orders = dataset("ORDERS", &[full(time, "/f/1"), field("ORDERS.ID")]);
    let orders = with(full(orders, "/d/0"), json!({"sql_metrics": ["ENERGY"]}));
    let metrics = [full(metric("ENERGY", &["ORDERS"]), "/m/3")];
    let catalog = made(&description(std::slice::from_ref(&orders), &metrics, &[]));
    let written = serde_json::to_value(whole(&*catalog, "")).unwrap();
    assert_eq!(written["datasets"], json!([delivered(&orders)]));
    assert_eq!(written["metrics"], json!([delivered(&metrics[0])]));
    assert!(!written.to_string().contains("source"));
    assert!(!written.to_string().contains("sql_metrics"));
}

#[test]
fn dis_10_1_the_business_metadata_passes_uninterpreted_and_none_is_invented() {
    let business = json!({
        "unit": {"physical": "no such unit"},
        "certification": {"status": "deprecated", "date": "1900-01-01", "authority": "x"},
    });
    let metrics = [
        with(metric("ENERGY", &[]), json!({"business": business.clone()})),
        metric("LOAD", &[]),
    ];
    let catalog = made(&description(&[], &metrics, &[]));
    let written = serde_json::to_value(whole(&*catalog, "")).unwrap();
    assert_eq!(written["metrics"][0]["business"], business);
    assert_eq!(written["metrics"][1].get("business"), None);
}

#[test]
fn dis_2_1_a_description_of_another_form_makes_no_catalog() {
    let good = two_datasets_and_three_metrics();
    let mut document: Value = serde_json::from_slice(good.document.bytes()).unwrap();
    assert!(try_made(&described(&document)).is_some());
    document["datasets"][0]["fields"][1]["a_later_member"] = json!(1);
    assert!(try_made(&described(&document)).is_none());
}

// Covers: behavior/discover/catalog.md#6
#[test]
fn dis_2_3_a_known_version_gives_no_content_whatever_the_page() {
    let catalog = made(&two_datasets_and_three_metrics());
    let first = page(&*catalog, "", &request(CatalogView::Full, 2, None));
    let version = first.catalog_version.clone();
    let cursor = first.next_cursor.unwrap().as_str().to_owned();
    for mut asked in [
        request(CatalogView::Full, 2, None),
        request(CatalogView::Full, 2, Some(cursor.clone())),
        request(CatalogView::List, 9, None),
    ] {
        asked.known = KnownVersions::These(vec![version.as_str().to_owned()]);
        let answer = catalog.page(None, &asked).unwrap();
        let CatalogPage::NotModified {
            catalog_version,
            language,
        } = answer
        else {
            panic!("the client has this version");
        };
        assert_eq!(
            (catalog_version, language.as_str()),
            (version.clone(), "und")
        );
        asked.cursor = Some("x".to_owned());
        assert_eq!(
            catalog.page(None, &asked),
            Err(CatalogRefusal::CursorInvalid)
        );
    }
}

// Covers: behavior/discover/catalog.md#14
#[test]
fn dis_2_4b_a_cursor_is_not_valid_for_another_limit_view_language_or_model() {
    let mut document = two_datasets_and_three_metrics();
    let catalog = made(&document);
    let first = page(&*catalog, "", &request(CatalogView::Full, 2, None));
    let cursor = Some(first.next_cursor.unwrap().as_str().to_owned());
    let refused = Err(CatalogRefusal::CursorInvalid);
    for (view, limit) in [(CatalogView::Full, 3), (CatalogView::List, 2)] {
        assert_eq!(
            catalog.page(None, &request(view, limit, cursor.clone())),
            refused
        );
    }
    document.model_hash = "sha256:other".to_owned();
    let asked = request(CatalogView::Full, 2, cursor);
    assert!(catalog.page(None, &asked).is_ok());
    assert_eq!(made(&document).page(None, &asked), refused);
}

/// An element translated to `de` and `fr`, one only to `fr`, one without texts.
fn translated_description() -> ModelDescription {
    let texts = json!({"label": "Orders", "description": "All orders"});
    let orders = with(dataset("ORDERS", &[]), texts.clone());
    let both = json!({"de": ["Aufträge", "Alle Aufträge"], "fr": ["Commandes", null]});
    let french = json!({"fr": ["Zones", "Toutes"]});
    description(
        &[
            with(orders, json!({"business": translated(both)})),
            with(
                with(dataset("ZONES", &[]), texts),
                json!({"business": translated(french)}),
            ),
            dataset("PLAIN", &[]),
        ],
        &[],
        &[],
    )
}

// Covers: behavior/discover/catalog.md#17
#[test]
fn dis_10_2a_a_text_without_translation_stays_and_its_element_says_so() {
    let catalog = made(&translated_description());
    let texts = |catalog: Catalog| -> Vec<Value> {
        let datasets = catalog.datasets.iter();
        datasets
            .map(|dataset| {
                let described = &dataset.described;
                json!([described.label, described.description, described.language])
            })
            .collect()
    };
    let german = whole(&*catalog, "de-CH, fr;q=0.5");
    assert_eq!(german.language.as_str(), "de");
    assert_eq!(
        texts(german),
        [
            json!(["Aufträge", "Alle Aufträge", null]),
            json!(["Orders", "All orders", "und"]),
            json!([null, null, null]),
        ]
    );
    let french = whole(&*catalog, "fr");
    assert_eq!(french.language.as_str(), "fr");
    assert_eq!(
        texts(french),
        [
            json!(["Commandes", "All orders", "und"]),
            json!(["Zones", "Toutes", null]),
            json!([null, null, null]),
        ]
    );
    let list = page(&*catalog, "fr", &request(CatalogView::List, 9, None));
    assert_eq!(texts(list)[0], json!(["Commandes", null, null]));
    let original = whole(&*catalog, "es, *");
    assert_eq!(original.language.as_str(), "und");
    assert_eq!(texts(original)[1], json!(["Orders", "All orders", null]));
}

// Covers: behavior/discover/catalog.md#18
#[test]
fn dis_2_2a_each_language_has_its_version_and_the_rest_never_changes() {
    let catalog = made(&translated_description());
    let (german, original) = (whole(&*catalog, "de"), whole(&*catalog, ""));
    assert_ne!(german.catalog_version, original.catalog_version);
    for (one, other) in german.datasets.iter().zip(&original.datasets) {
        assert_eq!(one.described.reference, other.described.reference);
        assert_eq!(one.described.business, other.described.business);
    }
    assert_eq!(
        whole(&*catalog, "DE").catalog_version,
        german.catalog_version
    );
}

/// The bytes that two replicas and every platform give (ENG-4.1). The version and the cursor were computed
/// apart, by another program.
#[test]
fn eng_4_1_a_catalog_its_version_and_its_cursor_are_always_the_same_bytes() {
    let personal = [("ORDERS", "DAY"), ("METRICS", "LOAD")];
    let one = page(
        &*made_with(&two_datasets_and_three_metrics(), &personal),
        "",
        &request(CatalogView::List, 2, None),
    );
    let written = to_canonical_json(&one).unwrap();
    let again = page(
        &*made_with(&two_datasets_and_three_metrics(), &personal),
        "",
        &request(CatalogView::List, 2, None),
    );
    assert_eq!(written, to_canonical_json(&again).unwrap());
    assert_eq!(
        one.catalog_version.as_str(),
        "acc-cat1:442c0aa59212e55996fc5f5245d8265c60907bf213ce688b6b0c10596e1b1f5f"
    );
    assert_eq!(
        one.next_cursor.unwrap().as_str(),
        "AAAAAAAAAALeWf-uvDgc_0wet-JXeMCX"
    );
}

proptest! {
    /// Any text, and any byte of a cursor changed for another, is an invalid cursor or a page of
    /// the same catalog, and never makes the program fail.
    #[test]
    fn dis_2_4b_a_changed_cursor_never_leaves_the_catalog(
        index in 0_usize..32,
        replacement in any::<char>(),
        text in ".{0,64}",
    ) {
        let catalog = made(&two_datasets_and_three_metrics());
        let first = page(&*catalog, "", &request(CatalogView::Full, 2, None));
        let cursor = first.next_cursor.clone().unwrap();
        let mut characters: Vec<char> = cursor.as_str().chars().collect();
        characters[index] = replacement;
        for cursor in [characters.into_iter().collect(), text] {
            let asked = request(CatalogView::Full, 2, Some(cursor));
            match catalog.page(None, &asked) {
                Err(refusal) => prop_assert_eq!(refusal, CatalogRefusal::CursorInvalid),
                Ok(CatalogPage::Page(page)) => {
                    prop_assert_eq!(&page.catalog_version, &first.catalog_version);
                }
                Ok(CatalogPage::NotModified { .. }) => prop_assert!(false),
            }
        }
    }

    /// For every number of elements and every limit, the pages together are the catalog.
    #[test]
    fn dis_2_4a_for_every_limit_the_pages_are_the_catalog(
        datasets in 0_usize..7,
        metrics in 0_usize..7,
    ) {
        let datasets: Vec<Value> =
            (0..datasets).map(|n| dataset(&format!("D{n}"), &[field(&format!("D{n}.F"))])).collect();
        let metrics: Vec<Value> = (0..metrics).map(|n| metric(&format!("M{n}"), &[])).collect();
        let catalog = made(&description(&datasets, &metrics, &[]));
        let whole = whole(&*catalog, "");
        let size = datasets.len() + metrics.len();
        for limit in 1..=size.max(1) {
            let pages = pages(&*catalog, CatalogView::Full, limit as u64);
            prop_assert_eq!(pages.len(), size.div_ceil(limit).max(1));
            prop_assert_eq!(joined(pages), whole.clone());
        }
    }
}
