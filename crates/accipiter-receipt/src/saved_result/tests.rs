use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use arrow::array::{
    ArrayRef, Decimal256Array, Int64Array, RecordBatch, StringArray, TimestampMillisecondArray,
    TimestampSecondArray,
};
use arrow::datatypes::i256;
use arrow::ipc::writer::{FileWriter, StreamWriter};
use parquet::arrow::arrow_writer::ArrowWriterOptions;
use parquet::arrow::{ArrowWriter, add_encoded_arrow_schema_to_metadata};
use parquet::file::metadata::KeyValue;
use parquet::file::properties::WriterProperties;

use super::*;
use crate::fingerprint::{Integer, Integer128, Value};

fn stream(batches: &[RecordBatch]) -> Vec<u8> {
    let mut writer = StreamWriter::try_new(Vec::new(), &batches[0].schema()).unwrap();
    for batch in batches {
        writer.write(batch).unwrap();
    }
    writer.finish().unwrap();
    writer.into_inner().unwrap()
}

/// The result saved with `bytes`, in a file that only this test has open.
fn saved(bytes: &[u8]) -> SavedResult {
    static NUMBER: AtomicU64 = AtomicU64::new(0);
    let number = NUMBER.fetch_add(1, Ordering::Relaxed);
    let name = format!("accipiter-saved-{}-{number}", std::process::id());
    let path = std::env::temp_dir().join(name);
    std::fs::write(&path, bytes).unwrap();
    let saved = SavedResult::open(File::open(&path).unwrap()).unwrap();
    // Windows removes no file that is open: there it stays in the temporary directory.
    let _ = std::fs::remove_file(&path);
    saved
}

fn check(bytes: &[u8], fingerprint: &str) -> Result<FingerprintCheck, ResultUnreadable> {
    saved(bytes).check_fingerprint(fingerprint)
}

fn zones(names: &[&str], counts: &[i64]) -> RecordBatch {
    let schema = Schema::new(vec![
        Field::new("zone", DataType::Utf8, false),
        Field::new("reading_count", DataType::Int64, true),
    ]);
    let columns: Vec<ArrayRef> = vec![
        Arc::new(StringArray::from(names.to_vec())),
        Arc::new(Int64Array::from(counts.to_vec())),
    ];
    RecordBatch::try_new(Arc::new(schema), columns).unwrap()
}

fn expected(rows: &[(&str, i64)]) -> String {
    let columns = [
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
    ];
    let mut accumulator = FingerprintAccumulator::new(&columns).unwrap();
    for (zone, count) in rows {
        let row = [
            Value::Text((*zone).to_owned()),
            Value::Integer(Integer::from(*count)),
        ];
        accumulator.add_row(&row).unwrap();
    }
    accumulator.finish().as_str().to_owned()
}

#[test]
fn rcp_6_3a_the_saved_result_matches_its_fingerprint_whatever_its_batches() {
    let bytes = stream(&[
        zones(&["North"], &[1250]),
        zones(&["South", "East"], &[7, 9]),
    ]);
    let fingerprint = expected(&[("South", 7), ("North", 1250), ("East", 9)]);
    assert_eq!(check(&bytes, &fingerprint), Ok(FingerprintCheck::Matches));
}

#[test]
fn rcp_6_3a_one_row_changed_differs() {
    let bytes = stream(&[zones(&["North", "South"], &[1250, 8])]);
    let fingerprint = expected(&[("North", 1250), ("South", 7)]);
    assert_eq!(check(&bytes, &fingerprint), Ok(FingerprintCheck::Differs));
}

#[test]
fn rcp_6_3a_a_file_that_is_not_an_arrow_stream_cannot_be_read() {
    assert_eq!(
        check(b"zone,count\nNorth,1\n", "acc-fp2:00"),
        Err(ResultUnreadable)
    );
}

#[test]
fn rcp_3_4a_a_fingerprint_of_an_earlier_version_is_of_another_algorithm() {
    let earlier = format!("acc-fp1:{}", "0".repeat(64));
    let bytes = stream(&[zones(&["North"], &[1250])]);
    assert_eq!(
        check(&bytes, &earlier),
        Ok(FingerprintCheck::AnotherAlgorithm)
    );
    assert_eq!(
        check(b"zone,count\nNorth,1\n", &earlier),
        Err(ResultUnreadable)
    );
}

#[test]
fn rcp_6_3a_a_128_bit_integer_is_read_signed_or_unsigned() {
    let big = i256::from_i128(i128::MAX) + i256::from_i128(5);
    let array = Decimal256Array::from(vec![big])
        .with_precision_and_scale(39, 0)
        .unwrap();
    let schema = Schema::new(vec![Field::new(
        "total",
        DataType::Decimal256(39, 0),
        false,
    )]);
    let batch = RecordBatch::try_new(Arc::new(schema), vec![Arc::new(array) as ArrayRef]).unwrap();
    let column = Column {
        name: "total".to_owned(),
        logical_type: LogicalType::Integer {
            bits: IntegerBits::OneHundredTwentyEight,
            signed: false,
        },
        nullable: false,
    };
    let mut accumulator = FingerprintAccumulator::new(&[column]).unwrap();
    let value = u128::try_from(i128::MAX).unwrap() + 5;
    accumulator
        .add_row(&[Value::Integer128(Integer128::Unsigned(value))])
        .unwrap();
    let fingerprint = accumulator.finish().as_str().to_owned();
    assert_eq!(
        check(&stream(&[batch]), &fingerprint),
        Ok(FingerprintCheck::Matches)
    );
}

/// The Parquet file of `batch` with a receipt inside, and its Arrow file.
fn exported(batch: &RecordBatch) -> [Vec<u8>; 2] {
    let mut parquet = ArrowWriter::try_new(Vec::new(), batch.schema(), None).unwrap();
    parquet.write(batch).unwrap();
    let entry = KeyValue::new(EXPORTED_RECEIPT.to_owned(), "a.b.c".to_owned());
    parquet.append_key_value_metadata(entry);
    let mut arrow = FileWriter::try_new(Vec::new(), &batch.schema()).unwrap();
    arrow.write(batch).unwrap();
    arrow.write_metadata(EXPORTED_RECEIPT, "a.b.c");
    arrow.finish().unwrap();
    [parquet.into_inner().unwrap(), arrow.into_inner().unwrap()]
}

// Covers: behavior/receipt/levels-and-functions.md#10a
#[test]
fn rcp_7_4_an_exported_file_has_its_receipt_and_the_fingerprint_of_its_rows() {
    let good = expected(&[("South", 7), ("North", 1250)]);
    let changed = exported(&zones(&["North", "South"], &[1250, 8]));
    let files = exported(&zones(&["North", "South"], &[1250, 7]));
    for (file, changed) in files.iter().zip(&changed) {
        assert_eq!(saved(file).receipt().as_deref(), Some("a.b.c"));
        assert_eq!(check(file, &good), Ok(FingerprintCheck::Matches));
        assert_eq!(check(changed, &good), Ok(FingerprintCheck::Differs));
        let cut = &file[..file.len() - 9];
        assert_eq!(saved(cut).receipt(), None);
        assert_eq!(check(cut, &good), Err(ResultUnreadable));
    }
}

#[test]
fn rcp_7_1_a_result_that_no_export_wrote_has_no_receipt() {
    let batch = zones(&["North"], &[1250]);
    assert_eq!(saved(&stream(std::slice::from_ref(&batch))).receipt(), None);
    let mut parquet = ArrowWriter::try_new(Vec::new(), batch.schema(), None).unwrap();
    parquet.write(&batch).unwrap();
    assert_eq!(saved(&parquet.into_inner().unwrap()).receipt(), None);
}

/// The schema of one column of timestamps of `unit`.
fn at(unit: TimeUnit) -> Schema {
    Schema::new(vec![Field::new(
        "at",
        DataType::Timestamp(unit, None),
        false,
    )])
}

/// A Parquet file of one timestamp, `milliseconds`, of a column that was in seconds.
fn of_seconds(milliseconds: i64) -> Vec<u8> {
    let values = TimestampMillisecondArray::from(vec![milliseconds]);
    let schema = Arc::new(at(TimeUnit::Millisecond));
    let batch = RecordBatch::try_new(schema, vec![Arc::new(values)]).unwrap();
    let mut properties = WriterProperties::default();
    add_encoded_arrow_schema_to_metadata(&at(TimeUnit::Second), &mut properties);
    let options = ArrowWriterOptions::new().with_properties(properties);
    let options = options.with_skip_arrow_metadata(true);
    let mut parquet =
        ArrowWriter::try_new_with_options(Vec::new(), batch.schema(), options).unwrap();
    parquet.write(&batch).unwrap();
    parquet.into_inner().unwrap()
}

// Covers: behavior/jobs/export.md#5b
#[test]
fn job_5_2b_timestamps_in_seconds_of_a_parquet_file_are_read_as_they_were() {
    let values = TimestampSecondArray::from(vec![1_800_000_001]);
    let schema = Arc::new(at(TimeUnit::Second));
    let batch = RecordBatch::try_new(schema, vec![Arc::new(values)]).unwrap();
    let arrow = saved(&stream(&[batch]));
    let (schema, _) = arrow.read().unwrap();
    let Ok(fingerprint) = arrow.fingerprint_as(&readings(&schema).unwrap()[0]) else {
        panic!("it is read");
    };
    let same = check(&of_seconds(1_800_000_001_000), &fingerprint);
    assert_eq!(same, Ok(FingerprintCheck::Matches));
    // A part of a second is a change that the type would hide.
    let altered = check(&of_seconds(1_800_000_001_001), &fingerprint);
    assert_eq!(altered, Ok(FingerprintCheck::Differs));
}
