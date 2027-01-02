use std::sync::Arc;

use arrow::array::{ArrayRef, Decimal256Array, Int64Array, RecordBatch, StringArray};
use arrow::datatypes::i256;
use arrow::ipc::writer::StreamWriter;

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
    assert_eq!(
        check_stream_fingerprint(&bytes, &fingerprint),
        Ok(FingerprintCheck::Matches)
    );
}

#[test]
fn rcp_6_3a_one_row_changed_differs() {
    let bytes = stream(&[zones(&["North", "South"], &[1250, 8])]);
    let fingerprint = expected(&[("North", 1250), ("South", 7)]);
    assert_eq!(
        check_stream_fingerprint(&bytes, &fingerprint),
        Ok(FingerprintCheck::Differs)
    );
}

#[test]
fn rcp_6_3a_a_file_that_is_not_an_arrow_stream_cannot_be_read() {
    assert_eq!(
        check_stream_fingerprint(b"zone,count\nNorth,1\n", "acc-fp2:00"),
        Err(StreamUnreadable)
    );
}

#[test]
fn rcp_3_4a_a_fingerprint_of_an_earlier_version_is_of_another_algorithm() {
    let earlier = format!("acc-fp1:{}", "0".repeat(64));
    let bytes = stream(&[zones(&["North"], &[1250])]);
    assert_eq!(
        check_stream_fingerprint(&bytes, &earlier),
        Ok(FingerprintCheck::AnotherAlgorithm)
    );
    assert_eq!(
        check_stream_fingerprint(b"zone,count\nNorth,1\n", &earlier),
        Err(StreamUnreadable)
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
        check_stream_fingerprint(&stream(&[batch]), &fingerprint),
        Ok(FingerprintCheck::Matches)
    );
}
