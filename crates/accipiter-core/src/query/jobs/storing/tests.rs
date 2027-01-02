//! Tests of the parts of a stored result.

use std::sync::Arc;

use arrow::array::{AsArray, Int64Array};
use arrow::datatypes::{DataType, Field, Int64Type, Schema};

use super::*;

/// A batch of `rows` rows from `first`.
fn batch(first: i64, rows: i64) -> RecordBatch {
    let schema = Schema::new(vec![Field::new("n", DataType::Int64, false)]);
    let values = Int64Array::from_iter_values(first..first + rows);
    RecordBatch::try_new(Arc::new(schema), vec![Arc::new(values)]).unwrap()
}

/// The parts of `batches`, the result of `work`, and its segments.
fn written(work: JobWork, batches: &[RecordBatch]) -> (Vec<Vec<u8>>, Vec<Segment>) {
    let mut writer = ResultWriter::new(work);
    let mut parts = Vec::new();
    for batch in batches {
        writer.add(batch).unwrap();
        parts.extend(std::iter::from_fn(|| writer.whole_part()));
    }
    writer.end_rows(&[]).unwrap();
    parts.extend(std::iter::from_fn(|| writer.whole_part()));
    parts.extend(std::iter::from_fn(|| writer.rest()));
    (parts, writer.segments())
}

/// The parts of `batches`.
fn parts(batches: &[RecordBatch]) -> Vec<Vec<u8>> {
    written(JobWork::Query, batches).0
}

/// The batches of `parts`.
fn read(parts: Vec<Vec<u8>>) -> Vec<RecordBatch> {
    let mut stored = StoredParts::new();
    let mut batches = Vec::new();
    for part in parts {
        stored.read(part);
        while let Some(batch) = stored.next().unwrap() {
            batches.push(batch);
        }
    }
    stored.finish().unwrap();
    batches
}

#[test]
fn job_1_4a_a_result_is_cut_in_parts_of_at_most_16_mib() {
    let batches = [batch(0, 3_000_000), batch(3_000_000, 1_500_000)];
    let parts = parts(&batches);
    assert_eq!(parts.len(), 3);
    assert!(parts.iter().all(|part| part.len() <= PART_BYTES));
    assert_eq!(read(parts), batches);
}

#[test]
fn job_1_4a_a_result_without_batches_has_no_part() {
    assert_eq!(parts(&[]), Vec::<Vec<u8>>::new());
}

#[test]
fn job_3_6_a_result_without_its_last_part_does_not_end() {
    let mut parts = parts(&[batch(0, 3_000_000)]);
    parts.pop();
    let mut stored = StoredParts::new();
    for part in parts {
        stored.read(part);
        while stored.next().unwrap().is_some() {}
    }
    assert!(stored.finish().is_err());
}

#[test]
fn job_6_1_a_page_is_read_from_the_segments_that_hold_it() {
    let pages = JobWork::Pages(std::num::NonZeroU64::MIN);
    let batches = [
        batch(0, 3_000_000),
        batch(3_000_000, 10),
        batch(3_000_010, 5),
    ];
    let (mut parts, segments) = written(pages, &batches);
    assert!(segments.len() > 2, "{segments:?}");
    let rows: u64 = segments.iter().map(|segment| segment.rows).sum();
    assert_eq!(rows, 3_000_015);
    let mut next = 0;
    for segment in segments {
        let rest = parts.split_off(usize::try_from(segment.parts).unwrap());
        let read = read(std::mem::replace(&mut parts, rest));
        for batch in read {
            let numbers = batch.column(0).as_primitive::<Int64Type>();
            let end = next + i64::try_from(numbers.len()).unwrap();
            assert!(numbers.values().iter().copied().eq(next..end));
            next = end;
        }
    }
    assert_eq!(next, 3_000_015);
    assert_eq!(parts.len(), 0);
}
