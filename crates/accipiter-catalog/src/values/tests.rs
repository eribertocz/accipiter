use proptest::prelude::*;

use super::*;

fn description() -> Vec<u8> {
    let field = |reference: &str, kind: &str| json!({ "reference": reference, "logical_type": { "kind": kind }, "is_time": false });
    let document = json!({
        "contract": "menura.model_description",
        "datasets": [
            { "name": "CUSTOMERS", "fields": [
                field("CUSTOMERS.SEGMENT", "text"),
                field("CUSTOMERS.segment", "text"),
                field("CUSTOMERS.Seg Ment", "text"),
                field("CUSTOMERS.OPENED", "date"),
            ]},
            { "name": "a.b \"c\"", "fields": [field("a.b \"c\".d.e", "text")] },
        ],
    });
    serde_json::to_vec(&document).unwrap()
}

fn asked(field: &str) -> ValuesAsked {
    ValuesAsked {
        field: field.to_owned(),
        contains: None,
        filter: None,
        limit: 1_000,
    }
}

fn question(asked: &ValuesAsked) -> Value {
    match FieldQuestions.question(&description(), asked).unwrap() {
        RequestForm::Query(question) => Value::Object(question),
        RequestForm::Sql(_) => panic!("the wide-table form"),
    }
}

fn filters(question: &Value) -> &Value {
    &question["nonportable_extensions"][0]["data"]["filters"]
}

#[test]
fn dis_5_1_dis_5_3a_the_question_has_the_field_alone_ordered_and_limited() {
    let expected = json!({
        "dimensions": ["\"CUSTOMERS\".\"SEGMENT\""],
        "nonportable_extensions": [{ "vendor_name": "COMMON", "data": {
            "namespace": "menura",
            "version": 1,
            "order_by": [{ "output": "SEGMENT", "direction": "asc", "nulls": "last" }],
            "limit": 1_000,
        }}],
    });
    assert_eq!(question(&asked("CUSTOMERS.SEGMENT")), expected);
}

#[test]
fn dis_5_3a_the_names_are_those_of_the_entry_and_never_a_reference_cut_at_a_dot() {
    for (reference, dimension, output) in [
        ("CUSTOMERS.segment", "\"CUSTOMERS\".\"segment\"", "segment"),
        (
            "CUSTOMERS.Seg Ment",
            "\"CUSTOMERS\".\"Seg Ment\"",
            "Seg Ment",
        ),
        ("a.b \"c\".d.e", "\"a.b \"\"c\"\"\".\"d.e\"", "d.e"),
    ] {
        let question = question(&asked(reference));
        assert_eq!(question["dimensions"], json!([dimension]));
        let order = &question["nonportable_extensions"][0]["data"]["order_by"][0];
        assert_eq!(order["output"], output);
    }
}

#[test]
fn dis_5_3a_a_field_that_is_not_in_the_catalog_byte_for_byte_is_not_found() {
    for reference in [
        "CUSTOMERS.HIDDEN",
        "customers.SEGMENT",
        "SEGMENT",
        "CUSTOMERS",
        "",
    ] {
        let refused = FieldQuestions.question(&description(), &asked(reference));
        assert_eq!(refused, Err(ValuesRefusal::NotFound), "{reference}");
    }
}

#[test]
fn dis_5_3_the_text_and_the_filter_are_two_filters_and_the_filter_is_not_read() {
    let asked = ValuesAsked {
        contains: Some("50%_o'x".to_owned()),
        filter: Some("not ' a filter OR".to_owned()),
        ..asked("CUSTOMERS.SEGMENT")
    };
    let expected = json!([
        "CONTAINS(LOWER(\"CUSTOMERS\".\"SEGMENT\"), LOWER('50%_o''x'))",
        "not ' a filter OR",
    ]);
    assert_eq!(filters(&question(&asked)), &expected);
}

#[test]
fn dis_5_3b_only_a_text_field_is_narrowed_by_a_text() {
    let asked = ValuesAsked {
        contains: Some("2026".to_owned()),
        ..asked("CUSTOMERS.OPENED")
    };
    let refused = FieldQuestions.question(&description(), &asked);
    assert_eq!(refused, Err(ValuesRefusal::ContainsNotText));
}

#[test]
fn dis_5_3a_a_description_of_another_form_is_not_read() {
    for document in ["", "{}", "[]"] {
        let refused = FieldQuestions.question(document.as_bytes(), &asked("CUSTOMERS.SEGMENT"));
        assert_eq!(refused, Err(ValuesRefusal::Unreadable), "{document}");
    }
}

proptest! {
    /// Read back as the compiler reads a literal, the text is one literal, equal to it.
    #[test]
    fn dis_5_3b_any_text_is_one_literal_equal_to_it(text in "[\\x00-\\x7f'\"%_\\\\áß\u{2028}😀-]{1,200}") {
        let asked = ValuesAsked { contains: Some(text.clone()), ..asked("CUSTOMERS.SEGMENT") };
        let question = question(&asked);
        let filter = filters(&question)[0].as_str().unwrap();
        let literal = filter
            .strip_prefix("CONTAINS(LOWER(\"CUSTOMERS\".\"SEGMENT\"), LOWER('").unwrap()
            .strip_suffix("'))").unwrap();
        prop_assert!(!literal.replace("''", "").contains('\''));
        prop_assert_eq!(literal.replace("''", "'"), text);
    }
}
