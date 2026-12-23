//! The tables of usage a replica holds (DIS-4.4a, DIS-4.4b).

use std::fmt::Write;
use std::sync::Arc;

use accipiter_ports::UtcDay;
use aws_lc_rs::digest::{SHA256, digest};

use super::counts::UseCounts;

/// How many requests of the last 30 days asked for each metric and field. Replicas that add up
/// the same counts have the same table, with the same digest.
#[derive(Debug, PartialEq, Eq)]
pub struct UsageTable {
    counts: UseCounts,
    digest: String,
}

impl Default for UsageTable {
    fn default() -> Self {
        Self::of(UseCounts::default())
    }
}

impl UsageTable {
    /// The table of `counts`.
    pub(super) fn of(counts: UseCounts) -> Self {
        let document = counts.document().unwrap_or_default();
        let digest = hexadecimal(digest(&SHA256, &document).as_ref());
        Self { counts, digest }
    }

    /// The count of the metric `reference`; zero for one nobody asked for.
    #[must_use]
    pub fn metric(&self, reference: &str) -> u64 {
        self.counts.metric(reference)
    }

    /// The count of the field `reference`; zero for one nobody asked for.
    #[must_use]
    pub fn field(&self, reference: &str) -> u64 {
        self.counts.dimension(reference)
    }

    /// The SHA-256 of the table, in lower-case hexadecimal, which a cursor carries (DIS-4.4b).
    #[must_use]
    pub fn digest(&self) -> &str {
        &self.digest
    }
}

/// The tables of the last two days, each with its day.
#[derive(Debug, Default)]
pub(super) struct Tables(Vec<(UtcDay, Arc<UsageTable>)>);

impl Tables {
    /// Whether the table of `day` is held.
    pub(super) fn has(&self, day: UtcDay) -> bool {
        self.0.iter().any(|(held, _)| *held == day)
    }

    /// Holds `table` as that of `day`, and only the one of the day before with it.
    pub(super) fn add(&mut self, day: UtcDay, table: UsageTable) {
        self.0.retain(|(held, _)| *held == day.plus(-1));
        self.0.push((day, Arc::new(table)));
    }

    /// The table in use on `day`, the latest of [`Self::usable`]; without one, an empty table.
    pub(super) fn current(&self, day: UtcDay) -> Arc<UsageTable> {
        let latest = self.usable(day).max_by_key(|(held, _)| *held);
        latest.map_or_else(Arc::default, |(_, table)| Arc::clone(table))
    }

    /// The table of [`Self::usable`] whose digest is `digest`; that of no table when there is
    /// none, so that a search without tables has pages too.
    pub(super) fn of_digest(&self, digest: &str, day: UtcDay) -> Option<Arc<UsageTable>> {
        let mut tables = self.usable(day).map(|(_, table)| table);
        let found = tables.find(|table| table.digest() == digest).cloned();
        found.or_else(|| Some(self.current(day)).filter(|table| table.digest() == digest))
    }

    /// The tables of `day` and of the day before.
    fn usable(&self, day: UtcDay) -> impl Iterator<Item = &(UtcDay, Arc<UsageTable>)> {
        let days = [day, day.plus(-1)];
        self.0.iter().filter(move |(held, _)| days.contains(held))
    }
}

/// `bytes` in lower-case hexadecimal.
fn hexadecimal(bytes: &[u8]) -> String {
    bytes.iter().fold(String::new(), |mut text, byte| {
        let _ = write!(text, "{byte:02x}");
        text
    })
}
