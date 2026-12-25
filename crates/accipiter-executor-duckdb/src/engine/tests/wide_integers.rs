//! EXD-5.5 at the ends of a 128-bit integer, on a real engine.

use super::*;
use crate::messages::EffectiveLimits;
use crate::publication::PublicationSources;

#[test]
fn exd_5_5_a_128_bit_integer_of_39_digits_arrives_whole() {
    let mut engine = opened("hugeint");
    let ends = [i128::MIN, i128::MAX];
    let query = WorkerQuery {
        sql: format!(
            "SELECT unnest(['{}'::HUGEINT, '{}'::HUGEINT, NULL]) AS big",
            ends[0], ends[1]
        ),
        parameters: Vec::new(),
        limits: EffectiveLimits {
            timeout_ms: 30_000,
            max_rows: 10,
            max_result_bytes: 1 << 20,
            memory_bytes: 256 << 20,
        },
        publication: PublicationSources {
            publication: "publication-7".to_owned(),
            databases: Vec::new(),
            catalogs: Vec::new(),
            default_database: None,
        },
    };
    let mut batches = Vec::new();
    let delivered = engine.execute(&query, &mut |batch| {
        batches.push(batch);
        Ok::<(), ()>(())
    });
    assert_eq!(delivered, Ok(()));
    let column = batches[0].column(0).as_any();
    let values = column.downcast_ref::<arrow::array::Decimal128Array>();
    let values: Vec<_> = values.unwrap().iter().collect();
    assert_eq!(values, [Some(ends[0]), Some(ends[1]), None]);
}
