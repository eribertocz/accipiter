//! Counts by name, and the document that keeps them: names and counts only (DIS-4.4a).

use std::collections::{BTreeMap, BTreeSet};

use accipiter_contracts::canonical::to_canonical_json;
use serde::{Deserialize, Serialize};

/// The names counted in one day, at most: a request that asks for another one leaves it out
/// (DIS-4.4a).
pub(super) const MAX_NAMES: usize = 20_000;

/// The largest count, which every reader of JSON keeps exact (RFC 8785).
const MAX_COUNT: u64 = (1 << 53) - 1;

/// How many requests asked for each metric and each field.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct UseCounts {
    dimensions: BTreeMap<String, u64>,
    metrics: BTreeMap<String, u64>,
}

impl UseCounts {
    /// Counts one request that asked for `metrics` and `dimensions`.
    pub(super) fn count(&mut self, metrics: &[String], dimensions: &[String]) {
        let room = MAX_NAMES.saturating_sub(self.metrics.len() + self.dimensions.len());
        let room = count_each(&mut self.metrics, metrics, room);
        count_each(&mut self.dimensions, dimensions, room);
    }

    /// Adds `other`. The order of several additions does not change the sum.
    pub(super) fn add(&mut self, other: Self) {
        add_each(&mut self.metrics, other.metrics);
        add_each(&mut self.dimensions, other.dimensions);
    }

    /// Whether nothing is counted.
    pub(super) fn is_empty(&self) -> bool {
        self.metrics.is_empty() && self.dimensions.is_empty()
    }

    /// The count of the metric `name`.
    pub(super) fn metric(&self, name: &str) -> u64 {
        self.metrics.get(name).copied().unwrap_or(0)
    }

    /// The count of the field `name`.
    pub(super) fn dimension(&self, name: &str) -> u64 {
        self.dimensions.get(name).copied().unwrap_or(0)
    }

    /// The document of the counts, in canonical JSON: equal counts give equal bytes.
    pub(super) fn document(&self) -> Option<Vec<u8>> {
        to_canonical_json(self).ok().map(String::into_bytes)
    }

    /// The counts of the document `bytes`; `None` when it is not one.
    pub(super) fn read(bytes: &[u8]) -> Option<Self> {
        serde_json::from_slice(bytes).ok()
    }
}

/// Adds one to each different name of `names`, with at most `room` new ones; gives the room left.
fn count_each(counts: &mut BTreeMap<String, u64>, names: &[String], mut room: usize) -> usize {
    for name in names.iter().collect::<BTreeSet<_>>() {
        if let Some(count) = counts.get_mut(name) {
            *count = sum(*count, 1);
        } else if room > 0 {
            counts.insert(name.clone(), 1);
            room -= 1;
        }
    }
    room
}

fn add_each(counts: &mut BTreeMap<String, u64>, others: BTreeMap<String, u64>) {
    for (name, other) in others {
        let count = counts.entry(name).or_default();
        *count = sum(*count, other);
    }
}

/// The sum of two counts, at most [`MAX_COUNT`].
fn sum(count: u64, other: u64) -> u64 {
    count.saturating_add(other).min(MAX_COUNT)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn names(range: std::ops::Range<usize>) -> Vec<String> {
        range.map(|number| format!("M{number}")).collect()
    }

    #[test]
    fn dis_4_4a_a_day_counts_at_most_20_000_names_and_goes_on_counting_those() {
        let mut counts = UseCounts::default();
        counts.count(&names(0..MAX_NAMES - 1), &[]);
        counts.count(&names(0..1), &["D.A".to_owned(), "D.B".to_owned()]);
        assert_eq!(counts.metric("M0"), 2);
        assert_eq!((counts.dimension("D.A"), counts.dimension("D.B")), (1, 0));
        counts.count(&["NEW".to_owned()], &["D.A".to_owned()]);
        assert_eq!((counts.metric("NEW"), counts.dimension("D.A")), (0, 2));
        assert_eq!(counts.metrics.len() + counts.dimensions.len(), MAX_NAMES);
    }

    #[test]
    fn dis_4_4a_a_sum_stays_exact_in_json_and_does_not_depend_on_the_order() {
        let of = |count| UseCounts {
            metrics: BTreeMap::from([("M".to_owned(), count)]),
            ..UseCounts::default()
        };
        let sum_of = |parts: [u64; 3]| {
            let mut total = UseCounts::default();
            for part in parts {
                total.add(of(part));
            }
            total
        };
        assert_eq!(sum_of([u64::MAX, 1, 2]), sum_of([2, u64::MAX, 1]));
        assert_eq!(sum_of([u64::MAX, 1, 2]).metric("M"), MAX_COUNT);
        assert!(sum_of([u64::MAX, 1, 2]).document().is_some());
    }

    #[test]
    fn dis_4_4_the_document_holds_names_and_counts_and_no_identity() {
        let mut counts = UseCounts::default();
        let (metric, field) = (["ENERGY".to_owned()], ["ZONES.NAME".to_owned()]);
        counts.count(&metric, &field);
        let document = counts.document().unwrap();
        assert_eq!(
            String::from_utf8(document.clone()).unwrap(),
            r#"{"dimensions":{"ZONES.NAME":1},"metrics":{"ENERGY":1}}"#
        );
        assert_eq!(UseCounts::read(&document), Some(counts));
        for other in [
            &b"{}"[..],
            b"[]",
            br#"{"dimensions":{},"metrics":{"M":-1}}"#,
        ] {
            assert_eq!(UseCounts::read(other), None);
        }
    }
}
