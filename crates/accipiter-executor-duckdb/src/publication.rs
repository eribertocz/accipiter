//! The tables of an adopted publication the executor may read, and the databases a request
//! needs attached (EXD-4.1, EXD-4.1a, EXD-4.1b, EXD-4.5, EXD-4.9, EXD-4.13, decision 0126).

mod resolution;
mod stated;
mod table_name;

use accipiter_ports::{PinKind, PublishedTable, UtcTimestamp};
use serde::{Deserialize, Serialize};

use crate::ducklake::metadata_file;
use crate::secret::SecretText;

pub use resolution::{NeededTables, sources_for};
pub use table_name::TableName;

/// The paths the engine reads for `table`, without the prefix of an attach string: its location
/// for a `live` table; the metadata file of its catalog and, when the manifest gives one, its data
/// path for a `DuckLake` table (EXD-3.2, EXD-4.5).
#[must_use]
pub fn read_paths(table: &PublishedTable) -> Vec<&str> {
    match (table.pin.kind, &table.catalog) {
        (PinKind::DucklakeSnapshot, Some(catalog)) => {
            let metadata = metadata_file(&catalog.location)
                .map_or(catalog.location.as_str(), |(file, _)| file);
            [Some(metadata), catalog.data_path.as_deref()]
                .into_iter()
                .flatten()
                .collect()
        }
        _ => vec![table.location.as_str()],
    }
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

/// One `DuckDB` file of `live` tables to attach read-only (EXD-4.1a, EXD-4.2).
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AttachedDatabase {
    /// The name it is attached under: the first part of a three-part source, or the plan's
    /// `data_source` for the default database (EXD-4.1, EXD-4.11).
    pub name: String,
    /// The `DuckDB` file it is read from (EXD-4.9).
    pub location: String,
    /// Whether a table the request needs is read from it. A database attached only for the
    /// relations the plan does not list raises no failure: it is left out when it cannot be
    /// attached (EXD-4.1a, decision 0081).
    pub required: bool,
    /// The key of an encrypted file (EXD-4.13), handed to the engine in memory (EXD-4.3).
    pub encryption_key: Option<SecretText>,
}

impl std::fmt::Debug for AttachedDatabase {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("AttachedDatabase")
            .field("name", &self.name)
            .field("required", &self.required)
            .finish_non_exhaustive()
    }
}

/// The snapshot a `DuckLake` catalog is attached at, and the directory of its data files when
/// the manifest gives one (EXD-4.4, EXD-4.5).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PinnedSnapshot {
    /// The `snapshot_id` of the catalog, as an integer.
    pub snapshot_id: u64,
    /// The `data_path` of the catalog.
    pub data_path: Option<String>,
}

/// One `DuckLake` catalog to attach read-only, once, under a name of its own that no `source`
/// can have, and the names the SQL reads its tables by (EXD-4.1b, EXD-4.5).
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AttachedCatalog {
    /// The attach string of its metadata catalog.
    pub location: String,
    /// The snapshot it is attached at (EXD-4.4).
    pub pinned: PinnedSnapshot,
    /// The names of its tables, those the request needs first.
    pub relations: Vec<NamedRelation>,
}

impl AttachedCatalog {
    /// The database name of the first of its tables that the request needs.
    #[must_use]
    pub fn needed_by(&self) -> Option<&str> {
        let needed = self.relations.iter().find(|relation| relation.required);
        needed.map(|relation| relation.database.as_str())
    }
}

impl std::fmt::Debug for AttachedCatalog {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("AttachedCatalog")
            .field("snapshot_id", &self.pinned.snapshot_id)
            .field("relations", &self.relations.len())
            .finish_non_exhaustive()
    }
}

/// The name of a relation the SQL reads and the table of the catalog it stands for (EXD-4.1b).
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct NamedRelation {
    /// The database name of EXD-4.1.
    pub database: String,
    /// The schema of the `source`.
    pub schema: String,
    /// The last part of the `source`.
    pub name: String,
    /// The `physical` of the table: one identifier, in the default schema of the catalog.
    pub physical: String,
    /// Whether the request needs it. One that is not needed is left out when the catalog does
    /// not hold its table.
    pub required: bool,
}

/// The publication a worker process reads for one request: its identifier and what is attached
/// for it (EXD-1.3, EXD-4.8).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PublicationSources {
    /// The `manifest_id` of the publication.
    pub publication: String,
    /// The files of `live` tables, in the order of their names.
    pub databases: Vec<AttachedDatabase>,
    /// The `DuckLake` catalogs, in the order of their locations.
    pub catalogs: Vec<AttachedCatalog>,
    /// The database made the default of the connection: the plan's `data_source`, when a
    /// relation of two parts is read (EXD-4.1).
    pub default_database: Option<String>,
}

#[cfg(test)]
mod tests;
