//! The fingerprint property of ENG-5.6 (RCP-3.1), on generated results: the fingerprint of a
//! result does not depend on the order of its rows nor on its split into Arrow batches, and one
//! changed value, column name or column type gives another (test case 2c of `standards.md`).

#![cfg(test)]

mod common;

use std::sync::Arc;

use accipiter_ports::{ReceiptIssuer, ResultColumn, TestClock};
use accipiter_receipt::{ReceiptComponent, ReceiptSigner};
use arrow::array::{ArrayRef, Int32Array, Int64Array, RecordBatch, StringArray};
use arrow::datatypes::{DataType, Field, Schema};
use common::{FIRST_SEED, Shared, clock, key};
use proptest::prelude::*;
use proptest::test_runner::{Config, FileFailurePersistence};
use serde_json::json;

/// One row of a generated result: a zone and a count, both nullable.
type Row = (Option<String>, Option<i32>);

/// What a generated result is fingerprinted with: the names of its two columns and the width of
/// its integer column.
#[derive(Clone, Copy)]
struct Shape {
    zone: &'static str,
    count: &'static str,
    bits: u8,
}

const SHAPE: Shape = Shape {
    zone: "zone",
    count: "reading_count",
    bits: 64,
};

/// At least 256 cases in every run, and each failing input kept beside the crate's sources as a
/// regression case (ENG-5.6).
fn config() -> Config {
    Config {
        cases: 256,
        failure_persistence: Some(Box::new(FileFailurePersistence::SourceParallel(
            "proptest-regressions",
        ))),
        ..Config::default()
    }
}

fn component() -> ReceiptComponent<Shared, TestClock> {
    ReceiptComponent::new(ReceiptSigner::new(
        key(FIRST_SEED),
        Shared::default(),
        clock(0),
    ))
}

fn columns(shape: Shape) -> Vec<ResultColumn> {
    vec![
        ResultColumn {
            name: shape.zone.to_owned(),
            logical_type: json!({"kind": "text"}),
            nullable: true,
        },
        ResultColumn {
            name: shape.count.to_owned(),
            logical_type: json!({"kind": "integer", "bits": shape.bits, "signed": true}),
            nullable: true,
        },
    ]
}

/// One Arrow batch of `rows`, with the columns of `shape`.
fn batch(shape: Shape, rows: &[Row]) -> RecordBatch {
    let zones: StringArray = rows.iter().map(|(zone, _)| zone.as_deref()).collect();
    let (count_type, counts): (DataType, ArrayRef) = if shape.bits == 32 {
        let counts: Int32Array = rows.iter().map(|(_, count)| *count).collect();
        (DataType::Int32, Arc::new(counts))
    } else {
        let counts: Int64Array = rows.iter().map(|(_, count)| count.map(i64::from)).collect();
        (DataType::Int64, Arc::new(counts))
    };
    let schema = Schema::new(vec![
        Field::new(shape.zone, DataType::Utf8, true),
        Field::new(shape.count, count_type, true),
    ]);
    RecordBatch::try_new(Arc::new(schema), vec![Arc::new(zones), counts]).unwrap()
}

/// The fingerprint of `rows` delivered in batches of the sizes `splits`, taken in turn; the last
/// batch holds what remains.
fn fingerprint(shape: Shape, rows: &[Row], splits: &[usize]) -> String {
    let issuer = component();
    let mut fingerprinter = issuer.fingerprinter(&columns(shape)).unwrap();
    let mut rest = rows;
    for size in splits.iter().copied().cycle().take(rows.len()) {
        if rest.is_empty() {
            break;
        }
        let (head, tail) = rest.split_at(size.min(rest.len()));
        fingerprinter.add(&batch(shape, head)).unwrap();
        rest = tail;
    }
    if rows.is_empty() {
        fingerprinter.add(&batch(shape, rows)).unwrap();
    }
    fingerprinter.finish()
}

fn row() -> impl Strategy<Value = Row> {
    (
        proptest::option::of("[A-Za-z ]{0,6}"),
        proptest::option::of(any::<i32>()),
    )
}

/// A generated result, the same rows in another order, and other batch sizes.
fn reordered() -> impl Strategy<Value = (Vec<Row>, Vec<Row>, Vec<usize>)> {
    proptest::collection::vec(row(), 0..40).prop_flat_map(|rows| {
        let shuffled = Just(rows.clone()).prop_shuffle();
        let splits = proptest::collection::vec(1_usize..8, 1..6);
        (Just(rows), shuffled, splits)
    })
}

/// A generated result of at least one row, and the position of one of its rows.
fn with_position() -> impl Strategy<Value = (Vec<Row>, usize)> {
    proptest::collection::vec(row(), 1..40).prop_flat_map(|rows| {
        let length = rows.len();
        (Just(rows), 0..length)
    })
}

/// `count` changed to another value: a null becomes 0, a number the next one.
fn other_count(count: Option<i32>) -> i32 {
    count.map_or(0, |value| value.wrapping_add(1))
}

proptest! {
    #![proptest_config(config())]

    #[test]
    fn eng_5_6_rcp_3_1_any_order_and_batch_split_give_the_same_fingerprint(
        (rows, shuffled, splits) in reordered()
    ) {
        let whole = fingerprint(SHAPE, &rows, &[rows.len().max(1)]);
        prop_assert_eq!(&fingerprint(SHAPE, &shuffled, &splits), &whole);
        prop_assert_eq!(&fingerprint(SHAPE, &rows, &splits), &whole);
    }

    #[test]
    fn eng_5_6_rcp_3_1_one_changed_value_gives_another_fingerprint(
        (rows, position) in with_position()
    ) {
        let mut changed = rows.clone();
        changed[position].1 = Some(other_count(changed[position].1));
        prop_assert_ne!(fingerprint(SHAPE, &rows, &[1]), fingerprint(SHAPE, &changed, &[1]));
    }

    #[test]
    fn eng_5_6_rcp_3_1_another_column_name_or_type_gives_another_fingerprint(
        (rows, _) in with_position()
    ) {
        let original = fingerprint(SHAPE, &rows, &[3]);
        let renamed = Shape { count: "count", ..SHAPE };
        let narrower = Shape { bits: 32, ..SHAPE };
        prop_assert_ne!(&fingerprint(renamed, &rows, &[3]), &original);
        prop_assert_ne!(&fingerprint(narrower, &rows, &[3]), &original);
    }
}
