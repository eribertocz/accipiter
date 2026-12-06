//! The tables of an adopted publication the executor may read, and the databases a request
//! needs attached (EXD-4.1, EXD-4.7, EXD-4.9, EXD-4.12, EXD-4.13, decision 0079).

use std::collections::{BTreeMap, BTreeSet};

use accipiter_ports::UtcTimestamp;
use serde::{Deserialize, Serialize};

use crate::failure::ExecutionError;
use crate::secret::SecretText;

/// The kind of the recipe of a table, `pin.kind` of the manifest (MG-REQ-0253.2).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PinKind {
    /// `ducklake_snapshot`.
    DucklakeSnapshot,
    /// `iceberg_snapshot`.
    IcebergSnapshot,
    /// `delta_version`.
    DeltaVersion,
    /// `parquet_files`.
    ParquetFiles,
    /// `connect`.
    Connect,
    /// `clickhouse_table`: a table of another engine's executor.
    OtherEngineTable,
    /// `live`.
    Live,
}

/// One table of the manifest, with what the executor reads of it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PublishedTable {
    /// `physical`: the relation the plan names.
    pub physical: String,
    /// `engine`: the engine the table is read with.
    pub engine: String,
    /// `location`: where it is read from, without credentials.
    pub location: String,
    /// `encrypted`.
    pub encrypted: bool,
    /// `pin.kind`.
    pub pin: PinKind,
}

/// The adopted publication: its identifier, the end of its rollback window and its tables.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Publication {
    /// The `manifest_id`.
    pub id: String,
    /// `readable_until` (MG-REQ-0255).
    pub readable_until: UtcTimestamp,
    /// The tables.
    pub tables: Vec<PublishedTable>,
}

/// The keys of encrypted tables, from the secrets store of Accipiter (EXD-4.13).
pub trait SourceKeys: Send + Sync + std::fmt::Debug {
    /// The key of the encrypted table `physical`, or `None` when the store has none.
    fn encryption_key(&self, physical: &str) -> Option<SecretText>;
}

/// One database to attach read-only (EXD-4.2).
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AttachedDatabase {
    /// The name it is attached under: the first part of a three-part source, or the plan's
    /// `data_source` for the default database (EXD-4.1, EXD-4.11).
    pub name: String,
    /// The `DuckDB` file it is read from (EXD-4.9).
    pub location: String,
    /// Whether it is made the default database of the connection (EXD-4.1).
    pub default: bool,
    /// Whether a table the request needs is read from it. A database attached only for the
    /// relations the lineage does not name raises no failure: it is left out when it cannot be
    /// attached (EXD-4.1, decision 0081).
    pub required: bool,
    /// The key of an encrypted file (EXD-4.13), handed to the engine in memory (EXD-4.3).
    pub encryption_key: Option<SecretText>,
}

impl std::fmt::Debug for AttachedDatabase {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("AttachedDatabase")
            .field("name", &self.name)
            .field("default", &self.default)
            .field("required", &self.required)
            .finish_non_exhaustive()
    }
}

/// The publication a worker process reads for one request: its identifier and the databases
/// attached for it (EXD-1.3, EXD-4.8).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PublicationSources {
    /// The `manifest_id` of the publication.
    pub publication: String,
    /// The databases, in the order of their names.
    pub databases: Vec<AttachedDatabase>,
}

/// The databases a request of a plan whose relations are `sources` and whose data source is
/// `data_source` needs from `publication`, at `now`.
///
/// # Errors
///
/// [`ExecutionError::VersionExpired`] once `readable_until` has passed (EXD-4.7);
/// `ACC_EXD_SOURCE_UNAVAILABLE` for a source with no table (EXD-4.1) or an encrypted table
/// without its key (EXD-4.13); `ACC_EXD_PIN_KIND_UNSUPPORTED` for a table that is not a `live`
/// `duckdb` table (EXD-4.9, EXD-4.12) or one name with several locations (EXD-4.1).
pub fn sources_for(
    publication: &Publication,
    sources: &BTreeSet<String>,
    data_source: &str,
    now: UtcTimestamp,
    keys: &dyn SourceKeys,
) -> Result<PublicationSources, ExecutionError> {
    if now > publication.readable_until {
        return Err(ExecutionError::VersionExpired);
    }
    let mut databases: BTreeMap<String, AttachedDatabase> = BTreeMap::new();
    for source in sources {
        let table = publication
            .tables
            .iter()
            .find(|table| table.physical == *source)
            .ok_or(ExecutionError::SourceUnavailable)?;
        let database = database_of(table, data_source, keys)?;
        match databases.get_mut(&database.name) {
            Some(known) if known.location != database.location => {
                return Err(ExecutionError::PinKindUnsupported);
            }
            Some(known) => known.default |= database.default,
            None => {
                databases.insert(database.name.clone(), database);
            }
        }
    }
    add_other_tables(&mut databases, publication, sources, data_source, keys);
    Ok(PublicationSources {
        publication: publication.id.clone(),
        databases: databases.into_values().collect(),
    })
}

/// Adds the databases of the `live` `duckdb` tables the lineage does not name, since a relation
/// scanned without any of its columns is in no `physical_inputs` (EXD-4.1, decision 0081): under
/// a name with needed tables, nothing more than their location; under another name, its
/// location when all its tables share one. They raise no failure: a table that cannot be read
/// is left out.
fn add_other_tables(
    databases: &mut BTreeMap<String, AttachedDatabase>,
    publication: &Publication,
    sources: &BTreeSet<String>,
    data_source: &str,
    keys: &dyn SourceKeys,
) {
    let mut others: BTreeMap<String, Option<AttachedDatabase>> = BTreeMap::new();
    let other_tables = publication
        .tables
        .iter()
        .filter(|table| !sources.contains(&table.physical));
    for table in other_tables {
        let Ok(mut database) = database_of(table, data_source, keys) else {
            continue;
        };
        if databases.contains_key(&database.name) {
            continue;
        }
        database.required = false;
        let entry = others
            .entry(database.name.clone())
            .or_insert_with(|| Some(database.clone()));
        if entry
            .as_ref()
            .is_some_and(|known| known.location != database.location)
        {
            *entry = None;
        }
    }
    for (name, database) in others {
        if let Some(database) = database {
            databases.insert(name, database);
        }
    }
}

/// The database `table` is read from.
fn database_of(
    table: &PublishedTable,
    data_source: &str,
    keys: &dyn SourceKeys,
) -> Result<AttachedDatabase, ExecutionError> {
    if table.pin != PinKind::Live || table.engine != "duckdb" {
        return Err(ExecutionError::PinKindUnsupported);
    }
    let encryption_key = if table.encrypted {
        Some(
            keys.encryption_key(&table.physical)
                .ok_or(ExecutionError::SourceUnavailable)?,
        )
    } else {
        None
    };
    let parts: Vec<&str> = table.physical.split('.').collect();
    let (name, default) = match parts.as_slice() {
        [catalog, _, _] => ((*catalog).to_owned(), false),
        [_, _] => (data_source.to_owned(), true),
        _ => return Err(ExecutionError::SourceUnavailable),
    };
    Ok(AttachedDatabase {
        name,
        location: table.location.clone(),
        default,
        required: true,
        encryption_key,
    })
}

#[cfg(test)]
mod tests;
