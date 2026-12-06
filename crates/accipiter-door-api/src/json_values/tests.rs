use arrow::array::{
    BinaryArray, Decimal128Array, Decimal256Array, FixedSizeBinaryArray, Float64Array, Int64Array,
    IntervalMonthDayNanoArray, ListArray, TimestampMicrosecondArray, UInt64Array,
};
use arrow::datatypes::{Int64Type, IntervalMonthDayNano, i256};
use serde_json::json;

use super::*;

#[test]
fn api_3_9_integers_beyond_2_53_are_strings() {
    let array = Int64Array::from(vec![
        Some(9_007_199_254_740_991),
        Some(-9_007_199_254_740_992),
        None,
    ]);
    assert_eq!(
        column_values(&array).unwrap(),
        [
            json!(9_007_199_254_740_991_i64),
            json!("-9007199254740992"),
            Value::Null
        ]
    );
    let unsigned = UInt64Array::from(vec![u64::MAX]);
    assert_eq!(
        column_values(&unsigned).unwrap(),
        [json!("18446744073709551615")]
    );
    let wide = Decimal256Array::from(vec![i256::from_i128(i128::MAX), i256::from_i128(7)])
        .with_precision_and_scale(39, 0)
        .unwrap();
    assert_eq!(
        column_values(&wide).unwrap(),
        [json!(i128::MAX.to_string()), json!(7)]
    );
}

#[test]
fn api_3_9_decimals_keep_exactly_their_scale() {
    let array = Decimal128Array::from(vec![125_000_050, -5, 0, 100])
        .with_precision_and_scale(18, 2)
        .unwrap();
    assert_eq!(
        column_values(&array).unwrap(),
        [
            json!("1250000.50"),
            json!("-0.05"),
            json!("0.00"),
            json!("1.00")
        ]
    );
    let whole = Decimal128Array::from(vec![-42])
        .with_precision_and_scale(10, 0)
        .unwrap();
    assert_eq!(column_values(&whole).unwrap(), [json!("-42")]);
}

#[test]
fn api_3_9_floats_binary_uuid_and_intervals() {
    let floats = Float64Array::from(vec![0.1, f64::NAN, f64::INFINITY, f64::NEG_INFINITY]);
    assert_eq!(
        column_values(&floats).unwrap(),
        [
            json!(0.1),
            json!("NaN"),
            json!("Infinity"),
            json!("-Infinity")
        ]
    );
    let binary = BinaryArray::from(vec![&b"f"[..], b"fo", b"foo", b""]);
    assert_eq!(
        column_values(&binary).unwrap(),
        [json!("Zg=="), json!("Zm8="), json!("Zm9v"), json!("")]
    );
    let uuid = FixedSizeBinaryArray::try_from_iter(std::iter::once([0xab_u8; 16])).unwrap();
    assert_eq!(
        column_values(&uuid).unwrap(),
        [json!("abababab-abab-abab-abab-abababababab")]
    );
    let interval = IntervalMonthDayNanoArray::from(vec![IntervalMonthDayNano::new(1, -2, 3)]);
    assert_eq!(
        column_values(&interval).unwrap(),
        [json!({"months": 1, "days": -2, "nanoseconds": "3"})]
    );
}

#[test]
fn api_3_9_timestamps_and_lists() {
    let zoned = TimestampMicrosecondArray::from(vec![0]).with_timezone("UTC");
    assert_eq!(
        column_values(&zoned).unwrap(),
        [json!("1970-01-01T00:00:00.000000Z")]
    );
    let local = TimestampMicrosecondArray::from(vec![1]);
    assert_eq!(
        column_values(&local).unwrap(),
        [json!("1970-01-01T00:00:00.000001")]
    );
    let list =
        ListArray::from_iter_primitive::<Int64Type, _, _>(vec![Some(vec![Some(1), None]), None]);
    assert_eq!(
        column_values(&list).unwrap(),
        [json!([1, null]), Value::Null]
    );
}
