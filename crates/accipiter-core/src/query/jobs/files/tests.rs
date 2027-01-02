//! Tests of the files of the exports: with one value of each type, read here and by a program that
//! is not Accipiter.

use std::path::{Path, PathBuf};
use std::process::Command;

use accipiter_ports::{ExportFormat, JobWork};
use arrow::array::{
    ArrayRef, BinaryArray, BooleanArray, Date32Array, Decimal128Array, Decimal256Array,
    FixedSizeBinaryArray, Float32Array, Float64Array, Int8Array, Int16Array, Int32Array,
    Int64Array, IntervalMonthDayNanoArray, ListArray, StringArray, Time64MicrosecondArray,
    TimestampMicrosecondArray, TimestampMillisecondArray, TimestampNanosecondArray,
    TimestampSecondArray, UInt8Array, UInt16Array, UInt32Array, UInt64Array,
};
use arrow::datatypes::{
    Int64Type, IntervalMonthDayNano, IntervalMonthDayNanoType, TimestampSecondType, i256,
};
use serde_json::{Value, json};

use super::super::storing::ResultWriter;
use super::*;

const RECEIPT: &str = "eyJhbGciOiJFZERTQSJ9.e30.c2lnbmF0dXJl";

/// One column: its name, its logical type, its values, and what another program reads in it: the
/// type and the values.
struct Typed {
    name: &'static str,
    logical: Value,
    values: ArrayRef,
    read: (&'static str, Value),
}

fn typed(
    name: &'static str,
    logical: Value,
    values: impl arrow::array::Array + 'static,
    read: (&'static str, Value),
) -> Typed {
    Typed {
        name,
        logical,
        values: Arc::new(values),
        read,
    }
}

/// The integers of each width.
fn integers() -> Vec<Typed> {
    let integer =
        |bits: u8, signed: bool| json!({"kind": "integer", "bits": bits, "signed": signed});
    let wide = Decimal256Array::from(vec![Some(i256::from_i128(i128::MIN)), None]);
    let wide = wide.with_precision_and_scale(39, 0).unwrap();
    let widest = i256::from_parts(u128::MAX, 0);
    let widest = Decimal256Array::from(vec![Some(widest), None]);
    let widest = widest.with_precision_and_scale(39, 0).unwrap();
    macro_rules! of {
        ($name:literal, $bits:literal, $signed:literal, $array:ty, $value:expr, $read:literal) => {
            typed(
                $name,
                integer($bits, $signed),
                <$array>::from(vec![Some($value), None]),
                ($read, json!([$value, null])),
            )
        };
    }
    vec![
        of!("int8", 8, true, Int8Array, i8::MIN, "int8"),
        of!("int16", 16, true, Int16Array, i16::MIN, "int16"),
        of!("int32", 32, true, Int32Array, i32::MIN, "int32"),
        of!("int64", 64, true, Int64Array, i64::MIN, "int64"),
        of!("uint8", 8, false, UInt8Array, u8::MAX, "uint8"),
        of!("uint16", 16, false, UInt16Array, u16::MAX, "uint16"),
        of!("uint32", 32, false, UInt32Array, u32::MAX, "uint32"),
        of!("uint64", 64, false, UInt64Array, u64::MAX, "uint64"),
        typed(
            "int128",
            integer(128, true),
            wide,
            ("decimal256(39, 0)", json!([i128::MIN.to_string(), null])),
        ),
        typed(
            "uint128",
            integer(128, false),
            widest,
            ("decimal256(39, 0)", json!([u128::MAX.to_string(), null])),
        ),
    ]
}

/// The floating-point numbers of each width.
fn floats() -> Vec<Typed> {
    vec![
        typed(
            "float32",
            json!({"kind": "float", "bits": 32}),
            Float32Array::from(vec![Some(-0.5), None]),
            ("float", json!([-0.5, null])),
        ),
        typed(
            "float64",
            json!({"kind": "float", "bits": 64}),
            Float64Array::from(vec![Some(0.1), None]),
            ("double", json!([0.1, null])),
        ),
    ]
}

/// The types that are neither integers, nor floating-point numbers, nor of time.
fn others() -> Vec<Typed> {
    let decimal = Decimal128Array::from(vec![Some(-123_456), None]);
    let decimal = decimal.with_precision_and_scale(10, 2).unwrap();
    let uuid = [Some([7_u8; 16]), None].into_iter();
    let uuid = FixedSizeBinaryArray::try_from_sparse_iter_with_size(uuid, 16).unwrap();
    let list = [Some(vec![Some(4), None, Some(-5)]), None];
    let list = ListArray::from_iter_primitive::<Int64Type, _, _>(list);
    let element = json!({"kind": "integer", "bits": 64, "signed": true});
    vec![
        typed(
            "boolean",
            json!({"kind": "boolean"}),
            BooleanArray::from(vec![Some(true), None]),
            ("bool", json!([true, null])),
        ),
        typed(
            "decimal",
            json!({"kind": "decimal", "precision": 10, "scale": 2}),
            decimal,
            ("decimal128(10, 2)", json!(["-1234.56", null])),
        ),
        typed(
            "text",
            json!({"kind": "text"}),
            StringArray::from(vec![Some("Ñandú 𐍈"), None]),
            ("string", json!(["Ñandú 𐍈", null])),
        ),
        typed(
            "binary",
            json!({"kind": "binary"}),
            BinaryArray::from(vec![Some(&[0_u8, 255, 16][..]), None]),
            ("binary", json!(["00ff10", null])),
        ),
        typed(
            "uuid",
            json!({"kind": "uuid"}),
            uuid,
            ("fixed_size_binary[16]", json!(["07".repeat(16), null])),
        ),
        typed(
            "list",
            json!({"kind": "list", "element": element}),
            list,
            ("list<item: int64>", json!([[4, null, -5], null])),
        ),
    ]
}

/// The types of time. `second` and `list` are the types in which the file has a timestamp in
/// seconds and a list of them, and `in_units` the value there.
fn times((second, list, in_units): (&'static str, &'static str, i64)) -> Vec<Typed> {
    const SECONDS: i64 = 1_800_000_001;
    let timestamp = |precision: &str, zoned: bool| json!({"kind": "timestamp", "precision": precision, "with_time_zone": zoned});
    vec![
        typed(
            "date",
            json!({"kind": "date"}),
            Date32Array::from(vec![Some(-1), None]),
            ("date32[day]", json!(["1969-12-31", null])),
        ),
        typed(
            "time",
            json!({"kind": "time"}),
            Time64MicrosecondArray::from(vec![Some(86_399_999_999), None]),
            ("time64[us]", json!([86_399_999_999_i64, null])),
        ),
        typed(
            "seconds",
            timestamp("s", false),
            TimestampSecondArray::from(vec![Some(SECONDS), None]),
            (second, json!([in_units, null])),
        ),
        typed(
            "list of seconds",
            json!({"kind": "list", "element": timestamp("s", false)}),
            ListArray::from_iter_primitive::<TimestampSecondType, _, _>([
                Some(vec![Some(SECONDS), None]),
                None,
            ]),
            (list, json!([[in_units, null], null])),
        ),
        typed(
            "milliseconds",
            timestamp("ms", true),
            TimestampMillisecondArray::from(vec![Some(-1), None]).with_timezone("UTC"),
            ("timestamp[ms, tz=UTC]", json!([-1, null])),
        ),
        typed(
            "microseconds",
            timestamp("us", false),
            TimestampMicrosecondArray::from(vec![Some(1_800_000_000_000_001), None]),
            ("timestamp[us]", json!([1_800_000_000_000_001_i64, null])),
        ),
        typed(
            "nanoseconds",
            timestamp("ns", true),
            TimestampNanosecondArray::from(vec![Some(i64::MAX), None]).with_timezone("UTC"),
            ("timestamp[ns, tz=UTC]", json!([i64::MAX, null])),
        ),
    ]
}

/// An interval and a list of them, which Parquet cannot hold (JOB-5.2b).
fn intervals() -> [Typed; 2] {
    let value = IntervalMonthDayNano::new(14, -3, 1_000_000_007);
    let list = [Some(vec![Some(value), None]), None];
    let list = ListArray::from_iter_primitive::<IntervalMonthDayNanoType, _, _>(list);
    let element = json!({"kind": "interval"});
    let of_lists = typed(
        "list of intervals",
        json!({"kind": "list", "element": element}),
        list,
        (
            "list<item: month_day_nano_interval>",
            json!([[[14, -3, 1_000_000_007], null], null]),
        ),
    );
    let alone = typed(
        "interval",
        json!({"kind": "interval"}),
        IntervalMonthDayNanoArray::from(vec![Some(value), None]),
        (
            "month_day_nano_interval",
            json!([[14, -3, 1_000_000_007], null]),
        ),
    );
    [alone, of_lists]
}

/// A column of each type that the file of `format` can have.
fn every_type(format: ExportFormat) -> Vec<Typed> {
    let second = match format {
        ExportFormat::Parquet => (
            "timestamp[ms]",
            "list<item: timestamp[ms]>",
            1_800_000_001_000,
        ),
        ExportFormat::Arrow => ("timestamp[s]", "list<item: timestamp[s]>", 1_800_000_001),
    };
    let columns = [integers(), floats(), others(), times(second)];
    let mut columns: Vec<_> = columns.into_iter().flatten().collect();
    if format == ExportFormat::Arrow {
        columns.extend(intervals());
    }
    columns
}

/// The batch of `columns`, and what the plan says of them.
fn result(columns: &[Typed]) -> (RecordBatch, Vec<ResultColumn>) {
    let described = columns.iter().map(|column| ResultColumn {
        name: column.name.to_owned(),
        logical_type: column.logical.clone(),
        nullable: true,
    });
    let described: Vec<_> = described.collect();
    let schema = Arc::new(schema_of(&described).unwrap());
    let values = columns.iter().map(|column| Arc::clone(&column.values));
    let batch = RecordBatch::try_new(schema, values.collect()).unwrap();
    (batch, described)
}

/// The file of `format` with `batches`, whose columns are `columns`.
fn file(format: ExportFormat, batches: &[RecordBatch], columns: &[ResultColumn]) -> Vec<u8> {
    let mut writer = ResultWriter::new(JobWork::Export(format));
    for batch in batches {
        writer.add(batch).unwrap();
    }
    writer.end_rows(columns).unwrap();
    let receipt = SignedReceipt::try_from(RECEIPT.to_owned()).unwrap();
    writer.seal(&receipt).unwrap();
    std::iter::from_fn(|| writer.rest())
        .collect::<Vec<_>>()
        .concat()
}

/// What `scripts/ci/external_reader.py` reads in `files`; `None` when it says that it skips, which
/// it does only outside CI and without network.
fn read_by_another(files: &[PathBuf]) -> Option<Vec<Value>> {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let interpreter = if cfg!(windows) { "python" } else { "python3" };
    let read = Command::new(interpreter)
        .arg(root.join("scripts/ci/external_reader.py"))
        .args(files)
        .output()
        .unwrap();
    let errors = String::from_utf8_lossy(&read.stderr);
    assert!(read.status.success(), "{errors}");
    if read.stdout.starts_with(b"skip ") {
        return None;
    }
    Some(serde_json::from_slice(&read.stdout).unwrap())
}

// Covers: behavior/jobs/export.md#5, behavior/jobs/export.md#5a
#[test]
fn job_5_2a_another_program_reads_a_value_of_each_type_and_the_receipt() {
    let place = std::env::temp_dir().join(format!("accipiter-files-{}", std::process::id()));
    std::fs::create_dir_all(&place).unwrap();
    let formats = [ExportFormat::Parquet, ExportFormat::Arrow];
    let files = formats.map(|format| {
        let (batch, columns) = result(&every_type(format));
        let path = place.join(format!("result.{format:?}"));
        std::fs::write(&path, file(format, &[batch], &columns)).unwrap();
        path
    });
    let read = read_by_another(&files);
    std::fs::remove_dir_all(&place).unwrap();
    let Some(read) = read else {
        return;
    };
    for (format, read) in formats.into_iter().zip(read) {
        assert_eq!(read["receipt"], RECEIPT, "{format:?}");
        let expected = every_type(format).into_iter().map(|column| {
            let (kind, values) = column.read;
            json!({"name": column.name, "type": kind, "nullable": true, "values": values})
        });
        let expected: Vec<_> = expected.collect();
        for (read, expected) in read["columns"].as_array().unwrap().iter().zip(&expected) {
            assert_eq!(read, expected, "{format:?}");
        }
        assert_eq!(read["columns"].as_array().unwrap().len(), expected.len());
    }
}

#[test]
fn job_5_2b_a_timestamp_that_does_not_fit_in_milliseconds_is_not_cut() {
    let column = typed(
        "seconds",
        json!({"kind": "timestamp", "precision": "s", "with_time_zone": false}),
        TimestampSecondArray::from(vec![i64::MAX]),
        ("", Value::Null),
    );
    let (batch, _) = result(&[column]);
    let mut writer = ResultWriter::new(JobWork::Export(ExportFormat::Parquet));
    assert!(writer.add(&batch).is_err());
}

/// A column whose logical type is `logical`.
fn column(logical: Value) -> ResultColumn {
    ResultColumn {
        name: "column".to_owned(),
        logical_type: logical,
        nullable: true,
    }
}

#[test]
fn job_5_2a_a_type_that_arrow_does_not_have_is_in_no_file() {
    let unknown = [
        json!({"kind": "another"}),
        json!({"kind": "integer", "bits": 7, "signed": true}),
        json!({"kind": "float", "bits": 16}),
        json!({"kind": "timestamp", "precision": "ps", "with_time_zone": false}),
        json!({"kind": "list", "element": {"kind": "another"}}),
    ];
    for logical in unknown {
        let columns = [column(logical)];
        assert!(ParquetFile::default().end_rows(&columns).is_err());
        assert!(ArrowFile::default().end_rows(&columns).is_err());
    }
}

#[test]
fn rcp_7_1_a_file_that_was_not_begun_takes_no_receipt() {
    let receipt = SignedReceipt::try_from(RECEIPT.to_owned()).unwrap();
    assert!(ParquetFile::default().seal(&receipt).is_err());
    assert!(ArrowFile::default().seal(&receipt).is_err());
}

#[test]
fn eng_4_1_the_same_result_gives_the_same_file() {
    for format in [ExportFormat::Parquet, ExportFormat::Arrow] {
        let (batch, columns) = result(&every_type(format));
        let batches = [batch.clone(), batch];
        assert_eq!(
            file(format, &batches, &columns),
            file(format, &batches, &columns)
        );
    }
}
