//! How fresh the data of each dataset of a user is, from the manifest of the publication and the
//! tables that back the dataset, never from the data (DIS-6.1 to DIS-6.5).

use std::collections::{BTreeMap, HashMap};

use accipiter_ports::{
    DatasetFreshness, DatasetFreshnesses, DatasetSources, FreshnessStatus, PublicationManifest,
    PublishedTable, TableHealth, UtcTimestamp, parse_instant,
};

use crate::description::Description;

/// The nanoseconds of a second.
const NANOSECONDS_PER_SECOND: i128 = 1_000_000_000;

/// Computes the freshness of the datasets of a user from the manifest (DIS-6.2).
#[derive(Debug, Clone, Copy, Default)]
pub struct ManifestFreshness;

impl DatasetFreshnesses for ManifestFreshness {
    fn freshness(
        &self,
        description: &[u8],
        sources: &[DatasetSources],
        manifest: &PublicationManifest,
        now: UtcTimestamp,
    ) -> Option<Vec<DatasetFreshness>> {
        let description = Description::read(description)?;
        let tables: HashMap<&str, &PublishedTable> = manifest
            .tables
            .iter()
            .map(|table| (table.name.as_str(), table))
            .collect();
        let sources: BTreeMap<&str, &[String]> = sources
            .iter()
            .map(|entry| (entry.dataset.as_str(), entry.sources.as_slice()))
            .collect();
        let datasets = description.datasets.into_iter().map(|dataset| {
            let name = dataset.described.reference.as_str().to_owned();
            let backing = sources
                .get(name.as_str())
                .and_then(|sources| versioned(sources, &tables));
            match backing {
                Some(backing) => of_tables(name, &backing, now),
                None => unknown(name),
            }
        });
        Some(datasets.collect())
    }
}

/// The tables of `sources`; `None` when there is none, one is not in the publication, or one is
/// live (DIS-6.1b).
fn versioned<'a>(
    sources: &[String],
    tables: &HashMap<&str, &'a PublishedTable>,
) -> Option<Vec<&'a PublishedTable>> {
    let backing: Vec<&PublishedTable> = sources
        .iter()
        .map(|source| {
            let table = tables.get(source.as_str())?;
            (!table.is_live_table()).then_some(*table)
        })
        .collect::<Option<_>>()?;
    (!backing.is_empty()).then_some(backing)
}

/// "No version; freshness unknown" (DIS-6.4).
const fn unknown(dataset: String) -> DatasetFreshness {
    DatasetFreshness {
        dataset,
        data_as_of: None,
        target_seconds: None,
        age_seconds: None,
        meets_target: None,
        status: FreshnessStatus::Unknown,
    }
}

/// The freshness of `dataset`, backed by `tables`, at `now`: the oldest instant, the smallest
/// target and the worst status (DIS-6.1a, DIS-6.1b).
fn of_tables(dataset: String, tables: &[&PublishedTable], now: UtcTimestamp) -> DatasetFreshness {
    let oldest = oldest(tables);
    let age_seconds = oldest.map(|(instant, _)| age_seconds(instant, now));
    let target_seconds = tables
        .iter()
        .filter_map(|table| table.target_seconds())
        .min();
    DatasetFreshness {
        dataset,
        data_as_of: oldest.map(|(_, text)| text.to_owned()),
        target_seconds,
        age_seconds,
        meets_target: age_seconds
            .zip(target_seconds)
            .map(|(age, target)| age <= target),
        status: worst(tables),
    }
}

/// The oldest `data_as_of` of `tables`, with the text of its manifest; `None` when a table has
/// none that is an instant.
fn oldest<'a>(tables: &[&'a PublishedTable]) -> Option<(UtcTimestamp, &'a str)> {
    let instants: Vec<(UtcTimestamp, &str)> = tables
        .iter()
        .map(|table| {
            let text = table.data_as_of.as_deref()?;
            Some((parse_instant(text)?, text))
        })
        .collect::<Option<_>>()?;
    instants.into_iter().min_by_key(|(instant, _)| *instant)
}

/// The whole seconds from `instant` to `now`, 0 for an instant after it (DIS-6.1a).
fn age_seconds(instant: UtcTimestamp, now: UtcTimestamp) -> u64 {
    let nanoseconds = now.unix_nanoseconds() - instant.unix_nanoseconds();
    u64::try_from(nanoseconds.max(0) / NANOSECONDS_PER_SECOND).unwrap_or(u64::MAX)
}

/// The worst status of `tables`, from `healthy` to `stale` to `degraded` (DIS-6.1b).
fn worst(tables: &[&PublishedTable]) -> FreshnessStatus {
    let any = |health| tables.iter().any(|table| table.health == health);
    if any(TableHealth::Degraded) {
        FreshnessStatus::Degraded
    } else if any(TableHealth::Stale) {
        FreshnessStatus::Stale
    } else {
        FreshnessStatus::Healthy
    }
}

#[cfg(test)]
mod tests;
