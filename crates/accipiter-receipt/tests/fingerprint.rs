//! The result fingerprint `acc-fp1` (RCP-3): the reference vectors of
//! `conformance/golden/fingerprint/` and the cases of `result-fingerprint.md`.

#![cfg(test)]

use std::path::{Path, PathBuf};

use accipiter_receipt::fingerprint::{
    Column, Decimal, FingerprintAccumulator, FloatBits, Integer, Integer128, IntegerBits, Interval,
    LogicalType, ResultFingerprint, TimestampPrecision, Value,
};
use serde_json::Value as Json;

fn vectors_directory() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../conformance/golden/fingerprint")
}

fn text(json: &Json) -> &str {
    json.as_str().unwrap()
}

fn number<T: std::str::FromStr>(json: &Json) -> T
where
    T::Err: std::fmt::Debug,
{
    text(json).parse().unwrap()
}

fn small(json: &Json) -> i64 {
    json.as_i64().unwrap()
}

fn integer_bits(bits: i64) -> IntegerBits {
    match bits {
        8 => IntegerBits::Eight,
        16 => IntegerBits::Sixteen,
        32 => IntegerBits::ThirtyTwo,
        64 => IntegerBits::SixtyFour,
        128 => IntegerBits::OneHundredTwentyEight,
        other => panic!("integer of {other} bits"),
    }
}

fn logical_type(json: &Json) -> LogicalType {
    match text(&json["type"]) {
        "boolean" => LogicalType::Boolean,
        "integer" => LogicalType::Integer {
            bits: integer_bits(small(&json["bits"])),
            signed: json["signed"].as_bool().unwrap(),
        },
        "decimal" => LogicalType::Decimal {
            precision: u8::try_from(small(&json["precision"])).unwrap(),
            scale: u8::try_from(small(&json["scale"])).unwrap(),
        },
        "float" => LogicalType::Float {
            bits: if small(&json["bits"]) == 32 {
                FloatBits::ThirtyTwo
            } else {
                FloatBits::SixtyFour
            },
        },
        "text" => LogicalType::Text,
        "date" => LogicalType::Date,
        "timestamp" => LogicalType::Timestamp {
            precision: match text(&json["precision"]) {
                "s" => TimestampPrecision::Seconds,
                "ms" => TimestampPrecision::Milliseconds,
                "us" => TimestampPrecision::Microseconds,
                "ns" => TimestampPrecision::Nanoseconds,
                other => panic!("timestamp precision {other}"),
            },
            with_time_zone: json["with_time_zone"].as_bool().unwrap(),
        },
        "time" => LogicalType::Time,
        "binary" => LogicalType::Binary,
        "uuid" => LogicalType::Uuid,
        "interval" => LogicalType::Interval,
        "list" => LogicalType::List {
            element: Box::new(logical_type(&json["element"])),
        },
        other => panic!("logical type {other}"),
    }
}

fn hexadecimal(json: &Json) -> Vec<u8> {
    let digits = text(json);
    (0..digits.len())
        .step_by(2)
        .map(|index| u8::from_str_radix(digits.get(index..index + 2).unwrap(), 16).unwrap())
        .collect()
}

fn integer(json: &Json) -> Integer {
    let digits = text(json);
    digits.parse::<i64>().map_or_else(
        |_| Integer::from(digits.parse::<u64>().unwrap()),
        Integer::from,
    )
}

fn integer128(json: &Json) -> Integer128 {
    let digits = text(json);
    digits.parse::<i128>().map_or_else(
        |_| Integer128::Unsigned(digits.parse().unwrap()),
        Integer128::Signed,
    )
}

fn value(json: &Json) -> Value {
    let Some(object) = json.as_object() else {
        assert!(json.is_null());
        return Value::Null;
    };
    let (kind, content) = object.iter().next().unwrap();
    match kind.as_str() {
        "boolean" => Value::Boolean(content.as_bool().unwrap()),
        "integer" => Value::Integer(integer(content)),
        "integer128" => Value::Integer128(integer128(content)),
        "decimal" => Value::Decimal(Decimal {
            scale: u8::try_from(small(&content["scale"])).unwrap(),
            unscaled: number(&content["unscaled"]),
        }),
        "float64" => Value::Float(f64::from_bits(
            u64::from_str_radix(text(content), 16).unwrap(),
        )),
        "float32" => Value::Float(f64::from(f32::from_bits(
            u32::from_str_radix(text(content), 16).unwrap(),
        ))),
        "text" => Value::Text(text(content).to_owned()),
        "date" => Value::Date(i32::try_from(small(content)).unwrap()),
        "timestamp_with_time_zone" => Value::TimestampWithTimeZone(number(content)),
        "timestamp_without_time_zone" => Value::TimestampWithoutTimeZone(number(content)),
        "time" => Value::Time(number(content)),
        "binary" => Value::Binary(hexadecimal(content)),
        "uuid" => Value::Uuid(hexadecimal(content).try_into().unwrap()),
        "interval" => Value::Interval(Interval {
            months: i32::try_from(small(&content["months"])).unwrap(),
            days: i32::try_from(small(&content["days"])).unwrap(),
            nanoseconds: number(&content["nanoseconds"]),
        }),
        "list" => Value::List(content.as_array().unwrap().iter().map(value).collect()),
        other => panic!("value kind {other}"),
    }
}

fn columns(json: &Json) -> Vec<Column> {
    json.as_array()
        .unwrap()
        .iter()
        .map(|column| Column {
            name: text(&column["name"]).to_owned(),
            logical_type: logical_type(&column["type"]),
            nullable: column["nullable"].as_bool().unwrap(),
        })
        .collect()
}

fn rows(json: &Json) -> Vec<Vec<Value>> {
    json.as_array()
        .unwrap()
        .iter()
        .map(|row| row.as_array().unwrap().iter().map(value).collect())
        .collect()
}

fn fingerprint_of(columns: &[Column], rows: &[Vec<Value>]) -> ResultFingerprint {
    let mut accumulator = FingerprintAccumulator::new(columns).unwrap();
    for row in rows {
        accumulator.add_row(row).unwrap();
    }
    accumulator.finish()
}

fn read_vector(path: &Path) -> (Vec<Column>, Vec<Vec<Value>>, String) {
    let vector: Json = serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap();
    (
        columns(&vector["columns"]),
        rows(&vector["rows"]),
        text(&vector["fingerprint"]).to_owned(),
    )
}

fn vector(name: &str) -> (Vec<Column>, Vec<Vec<Value>>, String) {
    read_vector(&vectors_directory().join(format!("{name}.json")))
}

fn zone_and_count() -> Vec<Column> {
    vec![
        Column {
            name: "zone".to_owned(),
            logical_type: LogicalType::Text,
            nullable: false,
        },
        Column {
            name: "reading_count".to_owned(),
            logical_type: LogicalType::Integer {
                bits: IntegerBits::SixtyFour,
                signed: true,
            },
            nullable: true,
        },
    ]
}

fn reading(zone: &str, count: i64) -> Vec<Value> {
    vec![
        Value::Text(zone.to_owned()),
        Value::Integer(Integer::from(count)),
    ]
}

fn float_column() -> Vec<Column> {
    vec![Column {
        name: "ratio".to_owned(),
        logical_type: LogicalType::Float {
            bits: FloatBits::SixtyFour,
        },
        nullable: true,
    }]
}

fn float_fingerprint(number: f64) -> ResultFingerprint {
    fingerprint_of(&float_column(), &[vec![Value::Float(number)]])
}

#[test]
fn rcp_3_3b_rust_reproduces_every_golden_vector() {
    let mut paths: Vec<PathBuf> = std::fs::read_dir(vectors_directory())
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .filter(|path| {
            path.extension()
                .is_some_and(|extension| extension == "json")
        })
        .collect();
    paths.sort();
    assert!(paths.len() >= 6, "the vectors of RCP-3.3b are missing");
    for path in paths {
        let (columns, rows, expected) = read_vector(&path);
        assert_eq!(
            fingerprint_of(&columns, &rows).as_str(),
            expected,
            "{}",
            path.display()
        );
    }
}

#[test]
fn rcp_3_3b_fingerprint_has_the_prefix_and_64_lower_case_hexadecimal_digits() {
    let (columns, rows, _) = vector("empty");
    let fingerprint = fingerprint_of(&columns, &rows);
    let digits = fingerprint.as_str().strip_prefix("acc-fp1:").unwrap();
    assert_eq!(digits.len(), 64);
    assert!(
        digits
            .chars()
            .all(|digit| matches!(digit, '0'..='9' | 'a'..='f'))
    );
    assert_eq!(fingerprint.to_string(), fingerprint.as_str());
}

#[test]
fn rcp_3_1_rows_in_another_order_give_the_same_fingerprint() {
    let (_, _, in_order) = vector("rows-in-order");
    let (_, _, reordered) = vector("rows-in-another-order");
    assert_eq!(in_order, reordered);
    let columns = zone_and_count();
    let forward = [reading("North", 1), reading("South", 2), reading("East", 3)];
    let backward = [reading("East", 3), reading("South", 2), reading("North", 1)];
    assert_eq!(
        fingerprint_of(&columns, &forward),
        fingerprint_of(&columns, &backward)
    );
}

#[test]
fn rcp_3_1_other_batch_splits_give_the_same_fingerprint() {
    let columns = zone_and_count();
    let rows: Vec<Vec<Value>> = (0..10).map(|index| reading("North", index)).collect();
    let whole = fingerprint_of(&columns, &rows);
    for batch_size in [1, 3, 4, 10] {
        let mut accumulator = FingerprintAccumulator::new(&columns).unwrap();
        for batch in rows.chunks(batch_size) {
            for row in batch {
                accumulator.add_row(row).unwrap();
            }
        }
        assert_eq!(accumulator.finish(), whole, "batches of {batch_size}");
    }
}

#[test]
fn rcp_3_1_one_changed_value_changes_the_fingerprint() {
    let columns = zone_and_count();
    let original = fingerprint_of(&columns, &[reading("North", 1), reading("South", 2)]);
    let changed = fingerprint_of(&columns, &[reading("North", 1), reading("South", 3)]);
    assert_ne!(original, changed);
}

#[test]
fn rcp_3_1_renamed_column_changes_the_fingerprint() {
    let columns = zone_and_count();
    let mut renamed = zone_and_count();
    renamed[0].name = "area".to_owned();
    let rows = [reading("North", 1)];
    assert_ne!(
        fingerprint_of(&columns, &rows),
        fingerprint_of(&renamed, &rows)
    );
}

#[test]
fn rcp_3_1_integer_width_and_nullability_change_the_fingerprint() {
    let columns = zone_and_count();
    let mut narrower = zone_and_count();
    narrower[1].logical_type = LogicalType::Integer {
        bits: IntegerBits::ThirtyTwo,
        signed: true,
    };
    let mut not_nullable = zone_and_count();
    not_nullable[1].nullable = false;
    let rows = [reading("North", 1)];
    let original = fingerprint_of(&columns, &rows);
    assert_ne!(original, fingerprint_of(&narrower, &rows));
    assert_ne!(original, fingerprint_of(&not_nullable, &rows));
}

#[test]
fn rcp_3_4_two_identical_rows_differ_from_one() {
    let (_, _, one) = vector("one-row");
    let (_, _, repeated) = vector("repeated-row");
    assert_ne!(one, repeated);
    let columns = zone_and_count();
    let single = fingerprint_of(&columns, &[reading("North", 1)]);
    let twice = fingerprint_of(&columns, &[reading("North", 1), reading("North", 1)]);
    assert_ne!(single, twice);
}

#[test]
fn rcp_3_2_accumulator_size_does_not_grow_with_rows() {
    // Case 7: the accumulator holds the 1024 lanes, the row count and the schema hash, and no
    // row; its size is fixed by its type, whatever the number of rows added.
    assert_eq!(
        std::mem::size_of::<FingerprintAccumulator>(),
        1024 * 4 + 8 + 32
    );
    let columns = zone_and_count();
    let mut accumulator = FingerprintAccumulator::new(&columns).unwrap();
    for index in 0..1000 {
        accumulator.add_row(&reading("North", index)).unwrap();
    }
    assert_eq!(std::mem::size_of_val(&accumulator), 1024 * 4 + 8 + 32);
}

#[test]
fn rcp_3_3b_every_nan_gives_the_same_fingerprint() {
    let canonical = float_fingerprint(f64::NAN);
    assert_eq!(
        float_fingerprint(f64::from_bits(0xFFF0_0000_0000_0123)),
        canonical
    );
    assert_eq!(
        float_fingerprint(f64::from_bits(0x7FF0_0000_0000_0001)),
        canonical
    );
    assert_eq!(
        float_fingerprint(f64::from(f32::from_bits(0xFFC0_0001))),
        canonical
    );
}

#[test]
fn rcp_3_3b_negative_zero_gives_the_fingerprint_of_positive_zero() {
    assert_eq!(float_fingerprint(-0.0), float_fingerprint(0.0));
}

#[test]
fn rcp_3_3b_float_of_32_bits_is_widened_exactly() {
    assert_ne!(
        float_fingerprint(f64::from(0.1_f32)),
        float_fingerprint(0.1)
    );
}

#[test]
fn rcp_3_3b_integer_of_128_bits_differs_from_the_same_number_in_64_bits() {
    let columns = vec![Column {
        name: "total".to_owned(),
        logical_type: LogicalType::Integer {
            bits: IntegerBits::OneHundredTwentyEight,
            signed: true,
        },
        nullable: false,
    }];
    let narrow = fingerprint_of(&columns, &[vec![Value::Integer(Integer::from(5_i64))]]);
    let wide = fingerprint_of(&columns, &[vec![Value::Integer128(Integer128::Signed(5))]]);
    assert_ne!(narrow, wide);
}

#[test]
fn rcp_3_3b_null_differs_from_every_empty_value() {
    let columns = vec![Column {
        name: "label".to_owned(),
        logical_type: LogicalType::Text,
        nullable: true,
    }];
    let null = fingerprint_of(&columns, &[vec![Value::Null]]);
    assert_ne!(
        null,
        fingerprint_of(&columns, &[vec![Value::Text(String::new())]])
    );
    assert_ne!(
        null,
        fingerprint_of(&columns, &[vec![Value::List(Vec::new())]])
    );
}
