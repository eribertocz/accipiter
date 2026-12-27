use std::sync::Arc;

use arrow::array::{Decimal128Array, StringArray};
use arrow::datatypes::{DataType, Field, Schema};
use serde_json::json;

use super::*;

fn columns() -> Vec<ResultColumn> {
    vec![
        ResultColumn {
            name: "zone".to_owned(),
            logical_type: json!({"kind": "text"}),
            nullable: false,
        },
        ResultColumn {
            name: "energy_kwh".to_owned(),
            logical_type: json!({"kind": "decimal", "precision": 18, "scale": 2}),
            nullable: true,
        },
    ]
}

fn batch(zones: Vec<&str>, energy: Vec<Option<i128>>) -> RecordBatch {
    let schema = Schema::new(vec![
        Field::new("zone", DataType::Utf8, false),
        Field::new("energy_kwh", DataType::Decimal128(18, 2), true),
    ]);
    let energy = Decimal128Array::from(energy)
        .with_precision_and_scale(18, 2)
        .unwrap();
    RecordBatch::try_new(
        Arc::new(schema),
        vec![Arc::new(StringArray::from(zones)), Arc::new(energy)],
    )
    .unwrap()
}

fn request_id() -> RequestId {
    RequestId::parse("0193a1b2-7c3d-7e4f-8a5b-6c7d8e9f0a1b").unwrap()
}

#[test]
fn api_4_1_the_receipt_goes_in_the_result_document() {
    let batches = [
        batch(vec!["North"], vec![Some(125_000_050)]),
        batch(vec!["South"], vec![None]),
    ];
    let receipt = SignedReceipt::try_from("a.b.c".to_owned()).unwrap();
    let body = result_document(request_id(), &columns(), &batches, &receipt, None).unwrap();
    let document: Value = serde_json::from_slice(&body).unwrap();
    assert_eq!(
        document,
        json!({
            "contract": "accipiter.result",
            "contract_version": "1.1.0",
            "request_id": "0193a1b2-7c3d-7e4f-8a5b-6c7d8e9f0a1b",
            "columns": [
                {"name": "zone", "type": "text", "nullable": false},
                {"name": "energy_kwh", "type": "decimal", "nullable": true,
                 "precision": 18, "scale": 2}
            ],
            "rows": [["North", "1250000.50"], ["South", null]],
            "receipt": "a.b.c"
        })
    );
    let again = result_document(request_id(), &columns(), &batches, &receipt, None).unwrap();
    assert_eq!(body, again, "the same result gives the same bytes");
}

#[test]
fn dis_5_3a_only_values_of_a_field_state_whether_there_may_be_more() {
    let batches = [batch(vec!["North", "South"], vec![None, None])];
    let receipt = SignedReceipt::try_from("a.b.c".to_owned()).unwrap();
    let written = |limit| {
        let body = result_document(request_id(), &columns(), &batches, &receipt, limit).unwrap();
        serde_json::from_slice::<Value>(&body).unwrap()
    };
    assert_eq!(written(None).get("may_have_more"), None);
    assert_eq!(written(Some(3))["may_have_more"], false);
    assert_eq!(written(Some(2))["may_have_more"], true);
}

#[test]
fn api_3_9_a_list_column_writes_its_element_without_name_and_nullable() {
    let column = ResultColumn {
        name: "readings".to_owned(),
        logical_type: json!({"kind": "list", "element":
            {"kind": "timestamp", "precision": "us", "with_time_zone": true}}),
        nullable: true,
    };
    assert_eq!(
        super::column(&column).unwrap(),
        json!({"name": "readings", "type": "list", "nullable": true,
               "element": {"type": "timestamp", "precision": "us", "with_time_zone": true}})
    );
}
