//! DIS-3.1a to DIS-3.1c, DIS-3.2a, DIS-8.3a: the bodies and the answers of the functions over
//! the catalog of a user.

#![cfg(test)]

use accipiter_contracts::codes::ErrorCode;
use accipiter_contracts::discover::{
    CatalogChange, ChangeKind, ChangesAnswer, CombinableBody, DiscoverBody, DiscoverRejection,
    ElementBody, ElementKind,
};
use accipiter_contracts::stage_one::{Rejection, RequestSizeLimit};
use accipiter_contracts::{NonEmptyText, Nullable, RequestId};
use serde_json::{Value, json};

fn read<B: DiscoverBody>(body: &Value) -> Result<B, DiscoverRejection> {
    let bytes = body.to_string().into_bytes();
    B::read(&bytes, RequestSizeLimit::DEFAULT).map(|(read, _, _)| read)
}

fn at<T>(location: &str) -> Result<T, DiscoverRejection> {
    Err(DiscoverRejection::Invalid {
        location: location.to_owned(),
    })
}

fn text(text: &str) -> NonEmptyText {
    NonEmptyText::try_from(text.to_owned()).unwrap()
}

#[test]
fn dis_3_1a_the_body_of_an_element_is_read_with_its_ticket() {
    let body = json!({"kind": "field", "reference": "ZONES.NAME", "session": "ticket"});
    let bytes = body.to_string().into_bytes();
    let (element, session, members) = ElementBody::read(&bytes, RequestSizeLimit::DEFAULT).unwrap();
    assert_eq!(element.kind, ElementKind::Field);
    assert_eq!(element.reference.as_str(), "ZONES.NAME");
    assert_eq!(session.unwrap().as_str(), "ticket");
    assert_eq!(Value::Object(members), body);
}

// Covers: behavior/discover/catalog.md#15
#[test]
fn dis_3_1b_a_member_unknown_missing_or_of_another_type_is_rejected_on_it() {
    let cases = [
        (json!({"kind": "table", "reference": "A"}), "/kind"),
        (json!({"kind": 1, "reference": "A"}), "/kind"),
        (json!({"kind": null, "reference": "A"}), "/kind"),
        (json!({"reference": "A"}), "/kind"),
        (json!({"kind": "metric"}), "/reference"),
        (json!({"kind": "metric", "reference": ["A"]}), "/reference"),
        (json!({"kind": "metric", "reference": ""}), "/reference"),
        (
            json!({"kind": "metric", "reference": "A", "session": 7}),
            "/session",
        ),
        (json!({"kind": "metric", "zeta": 1, "a/b": 1}), "/a~1b"),
        (json!([]), ""),
        (json!(null), ""),
    ];
    for (body, location) in cases {
        assert_eq!(read::<ElementBody>(&body), at(location), "{body}");
    }
    for bytes in [&b""[..], b"{", b"\xff"] {
        let read = ElementBody::read(bytes, RequestSizeLimit::DEFAULT);
        assert_eq!(read.map(|_| ()), at(""));
    }
}

#[test]
fn dis_3_1c_types_come_before_ranges_in_the_order_of_the_rule() {
    let body = json!({"kind": "metric", "reference": "", "session": 7});
    assert_eq!(read::<ElementBody>(&body), at("/session"));
    let body = json!({"kind": 1, "reference": 2, "session": 3});
    assert_eq!(read::<ElementBody>(&body), at("/kind"));
    let body = json!({"metrics": [], "session": 3});
    assert_eq!(read::<CombinableBody>(&body), at("/session"));
}

#[test]
fn dis_3_1b_a_body_over_the_limit_is_too_large() {
    let read = ElementBody::read(b"{}", RequestSizeLimit::new(1));
    let rejection = read.map(|_| ()).unwrap_err();
    assert_eq!(rejection, DiscoverRejection::Request(Rejection::TooLarge));
    let request_id = RequestId::parse("019aca6b-3c00-7000-8000-000000000001").unwrap();
    let error = rejection.error(request_id).document();
    assert_eq!(
        error.unwrap().code.as_str(),
        ErrorCode::RecRequestTooLarge.text()
    );
}

#[test]
fn dis_3_2a_one_to_fifty_different_metrics() {
    let names = |count: usize| -> Vec<String> { (0..count).map(|n| format!("M{n}")).collect() };
    for count in [1, 50] {
        let body = read::<CombinableBody>(&json!({"metrics": names(count)})).unwrap();
        assert_eq!(body.metrics().len(), count);
        assert_eq!(body.metrics()[0].as_str(), "M0");
    }
    let cases = [
        (json!({}), "/metrics"),
        (json!({"metrics": "M"}), "/metrics"),
        (json!({"metrics": []}), "/metrics"),
        (json!({"metrics": names(51)}), "/metrics"),
        (json!({"metrics": ["A", 1]}), "/metrics/1"),
        (json!({"metrics": ["A", ""]}), "/metrics/1"),
        (json!({"metrics": ["A", "B", "A"]}), "/metrics/2"),
    ];
    for (body, location) in cases {
        assert_eq!(read::<CombinableBody>(&body), at(location), "{body}");
    }
}

#[test]
fn dis_8_3a_the_news_are_written_with_null_and_without_an_absent_reference() {
    let change = |kind, reference, change, previous: Option<&str>| CatalogChange {
        kind,
        reference: text(reference),
        change,
        previous_reference: previous.map(text),
    };
    let mut answer = ChangesAnswer {
        model: text("b"),
        previous_model: Nullable::Null,
        changes: Vec::new(),
    };
    assert_eq!(
        serde_json::to_value(&answer).unwrap(),
        json!({"model": "b", "previous_model": null, "changes": []})
    );
    answer.previous_model = Nullable::Value(text("a"));
    answer.changes = vec![
        change(ElementKind::Field, "Z.N", ChangeKind::Renamed, Some("Z.T")),
        change(ElementKind::Metric, "E", ChangeKind::Changed, None),
    ];
    assert_eq!(
        serde_json::to_value(&answer).unwrap()["changes"],
        json!([
            {"kind": "field", "reference": "Z.N", "change": "renamed", "previous_reference": "Z.T"},
            {"kind": "metric", "reference": "E", "change": "changed"}
        ])
    );
}

/// The order of the news is that of the two enumerations.
#[test]
fn dis_8_3a_kinds_and_changes_are_ordered_as_the_news_are() {
    use ChangeKind::{Added, Changed, Removed, Renamed};
    use ElementKind::{Dataset, Field, Metric};
    assert!(Dataset < Field && Field < Metric);
    assert!(Removed < Renamed && Renamed < Added && Added < Changed);
}
