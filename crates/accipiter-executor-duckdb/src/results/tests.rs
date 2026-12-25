//! EXD-5.5, EXD-5.6 and REC-8.5 on batches built by hand, in the shapes the engine delivers.

use std::sync::Arc;

use arrow::array::{
    Decimal128Array, Decimal256Array, Float64Array, Int32Array, Int32Builder, ListBuilder,
    TimestampMicrosecondArray,
};
use arrow::datatypes::i256;
use serde_json::json;

use super::*;

fn column(name: &str, logical_type: serde_json::Value, nullable: bool) -> ResultColumn {
    ResultColumn {
        name: name.to_owned(),
        logical_type: serde_json::from_value(logical_type).unwrap(),
        nullable,
    }
}

fn batch(fields: Vec<Field>, columns: Vec<ArrayRef>) -> RecordBatch {
    RecordBatch::try_new(Arc::new(Schema::new(fields)), columns).unwrap()
}

fn typed_columns() -> Vec<ResultColumn> {
    let integer = json!({"kind": "integer", "bits": 32, "signed": true});
    vec![
        column(
            "b",
            json!({"kind": "integer", "bits": 128, "signed": true}),
            true,
        ),
        column(
            "d",
            json!({"kind": "decimal", "precision": 10, "scale": 2}),
            false,
        ),
        column(
            "t",
            json!({"kind": "timestamp", "precision": "ms", "with_time_zone": true}),
            true,
        ),
        column("u", json!({"kind": "uuid"}), true),
        column("l", json!({"kind": "list", "element": integer}), true),
        column("i", json!({"kind": "interval"}), true),
        column("n", json!({"kind": "time"}), true),
    ]
}

#[test]
fn exd_5_5_each_logical_type_has_the_arrow_type_of_the_contract() {
    let schema = result_schema(&typed_columns()).unwrap();
    let types: Vec<DataType> = schema
        .fields()
        .iter()
        .map(|field| field.data_type().clone())
        .collect();
    let list = DataType::List(Arc::new(Field::new("item", DataType::Int32, true)));
    let expected = vec![
        DataType::Decimal256(39, 0),
        DataType::Decimal128(10, 2),
        DataType::Timestamp(TimeUnit::Millisecond, Some("UTC".into())),
        DataType::FixedSizeBinary(16),
        list,
        DataType::Interval(IntervalUnit::MonthDayNano),
        DataType::Time64(TimeUnit::Microsecond),
    ];
    assert_eq!(types, expected);
    let uuid_extension = schema.field(3).metadata().get(EXTENSION_NAME);
    assert_eq!(uuid_extension.map(String::as_str), Some(UUID_EXTENSION));
    assert!(!schema.field(1).is_nullable());
}

/// A batch in the representations the engine delivers: a `HUGEINT` as `Decimal128(38, 0)`, an
/// instant in `Etc/UTC`, a UUID as text and a list whose element is named `l`.
fn engine_batch() -> RecordBatch {
    let element = Arc::new(Field::new("l", DataType::Int32, true));
    let mut lists = ListBuilder::new(Int32Builder::new()).with_field(element.clone());
    lists.values().append_value(1);
    lists.values().append_null();
    lists.append(true);
    let zone = Some("Etc/UTC".into());
    let hugeint = Decimal128Array::from(vec![i128::from(i64::MAX) * 1000]);
    batch(
        vec![
            Field::new("h", DataType::Decimal128(38, 0), true),
            Field::new("t", DataType::Timestamp(TimeUnit::Microsecond, zone), true),
            Field::new("u", DataType::Utf8, true),
            Field::new("l", DataType::List(element), true),
        ],
        vec![
            Arc::new(hugeint.with_precision_and_scale(38, 0).unwrap()),
            Arc::new(
                TimestampMicrosecondArray::from(vec![1_700_000_000_000_000])
                    .with_timezone("Etc/UTC"),
            ),
            Arc::new(StringArray::from(vec![
                "a0eebc99-9c0b-4ef8-bb6d-6bb9bd380a11",
            ])),
            Arc::new(lists.finish()),
        ],
    )
}

#[test]
fn exd_5_5_the_representations_of_the_engine_are_converted_without_loss() {
    let integer = json!({"kind": "integer", "bits": 32, "signed": true});
    let instant = json!({"kind": "timestamp", "precision": "us", "with_time_zone": true});
    let columns = vec![
        column(
            "h",
            json!({"kind": "integer", "bits": 128, "signed": true}),
            true,
        ),
        column("t", instant, true),
        column("u", json!({"kind": "uuid"}), true),
        column("l", json!({"kind": "list", "element": integer}), true),
    ];
    let schema = result_schema(&columns).unwrap();
    let conformed = conform(&engine_batch(), &schema).unwrap();
    assert_eq!(conformed.schema(), schema);
    let uuid = conformed
        .column(2)
        .as_any()
        .downcast_ref::<FixedSizeBinaryArray>()
        .unwrap();
    assert_eq!(uuid.value(0)[..4], [0xa0, 0xee, 0xbc, 0x99]);
    let instants = conformed
        .column(1)
        .as_any()
        .downcast_ref::<TimestampMicrosecondArray>()
        .unwrap();
    assert_eq!(instants.value(0), 1_700_000_000_000_000);
}

#[test]
fn exd_5_5_the_ends_of_a_128_bit_integer_keep_their_39_digits() {
    let columns = &typed_columns()[..1];
    let ends = [i128::MIN, i128::MAX, 10_i128.pow(38), 0];
    let field = Field::new("b", DataType::Decimal128(38, 0), true);
    let delivered = batch(
        vec![field],
        vec![Arc::new(
            Decimal128Array::from(ends.to_vec())
                .with_precision_and_scale(38, 0)
                .unwrap(),
        )],
    );
    let schema = result_schema(columns).unwrap();
    let conformed = conform(&delivered, &schema).unwrap();
    let values = conformed.column(0).as_any();
    let values = values.downcast_ref::<Decimal256Array>().unwrap();
    for (row, end) in ends.into_iter().enumerate() {
        assert_eq!(values.value(row), i256::from_i128(end));
    }
}

#[test]
fn exd_5_6_nan_leaves_as_nan() {
    let schema = result_schema(&[column("f", json!({"kind": "float", "bits": 64}), true)]).unwrap();
    let delivered = batch(
        vec![Field::new("f", DataType::Float64, true)],
        vec![Arc::new(Float64Array::from(vec![f64::NAN, f64::INFINITY]))],
    );
    let conformed = conform(&delivered, &schema).unwrap();
    let values = conformed
        .column(0)
        .as_any()
        .downcast_ref::<Float64Array>()
        .unwrap();
    assert!(values.value(0).is_nan());
    assert_eq!(values.value(1), f64::INFINITY);
    assert_eq!(values.null_count(), 0);
}

#[test]
fn rec_8_5_a_result_that_does_not_match_the_plan_is_refused() {
    let schema = result_schema(&[column(
        "n",
        json!({"kind": "integer", "bits": 32, "signed": true}),
        false,
    )])
    .unwrap();
    let ints = |values: Vec<Option<i32>>| -> ArrayRef { Arc::new(Int32Array::from(values)) };
    let wrong_name = batch(
        vec![Field::new("m", DataType::Int32, true)],
        vec![ints(vec![Some(1)])],
    );
    let wrong_type = batch(
        vec![Field::new("n", DataType::Float64, true)],
        vec![Arc::new(Float64Array::from(vec![1.0]))],
    );
    let null_in_not_nullable = batch(
        vec![Field::new("n", DataType::Int32, true)],
        vec![ints(vec![None])],
    );
    let two_columns = batch(
        vec![
            Field::new("n", DataType::Int32, true),
            Field::new("o", DataType::Int32, true),
        ],
        vec![ints(vec![Some(1)]), ints(vec![Some(2)])],
    );
    for delivered in [wrong_name, wrong_type, null_in_not_nullable, two_columns] {
        assert_eq!(conform(&delivered, &schema), Err(SchemaMismatch));
    }
    let unsupported = [column("x", json!({"kind": "unsupported"}), true)];
    assert_eq!(result_schema(&unsupported), Err(SchemaMismatch));
}

#[test]
fn exd_5_5_each_width_and_precision_has_its_arrow_type() {
    let integers = [
        (8, true, DataType::Int8),
        (16, true, DataType::Int16),
        (32, true, DataType::Int32),
        (64, true, DataType::Int64),
        (8, false, DataType::UInt8),
        (16, false, DataType::UInt16),
        (32, false, DataType::UInt32),
        (64, false, DataType::UInt64),
        (128, false, DataType::Decimal256(39, 0)),
    ];
    for (bits, signed, expected) in integers {
        assert_eq!(integer_type(bits, signed), Ok(expected));
    }
    assert_eq!(integer_type(24, true), Err(SchemaMismatch));
    let floats = [(32, DataType::Float32), (64, DataType::Float64)];
    for (bits, expected) in floats {
        assert_eq!(data_type(&LogicalType::Float { bits }), Ok(expected));
    }
    assert_eq!(
        data_type(&LogicalType::Float { bits: 16 }),
        Err(SchemaMismatch)
    );
    let precisions = [
        (TimestampPrecision::Seconds, TimeUnit::Second),
        (TimestampPrecision::Milliseconds, TimeUnit::Millisecond),
        (TimestampPrecision::Microseconds, TimeUnit::Microsecond),
        (TimestampPrecision::Nanoseconds, TimeUnit::Nanosecond),
    ];
    for (precision, expected) in precisions {
        assert_eq!(time_unit(precision), expected);
    }
}
