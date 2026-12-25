//! Which files and catalogs a request needs attached, and under which names: from the tables of
//! the publication alone (EXD-4.1, EXD-4.1a, EXD-4.1b).

use std::collections::{BTreeMap, BTreeSet};

use accipiter_ports::{PinKind, PublishedTable, UtcTimestamp};

use super::{
    AttachedCatalog, AttachedDatabase, NamedRelation, PinnedSnapshot, Publication,
    PublicationSources, SourceKeys,
};
use crate::ducklake::pinned_snapshot;
use crate::failure::ExecutionError;
use crate::secret::SecretText;

/// The relations a plan names, as the executor resolves them (EXD-4.1).
#[derive(Debug, Clone, Copy)]
pub struct NeededTables<'a> {
    /// The needed sources of the plan.
    pub sources: &'a BTreeSet<String>,
    /// Whether they are every relation the SQL scans: `cache_key.data_versions` is not `null`.
    /// Otherwise one scanned without any of its columns is in no list of the plan (decision
    /// 0081).
    pub all_listed: bool,
    /// The plan's `data_source`: the name of the default database.
    pub data_source: &'a str,
}

/// What a request that needs `needed` reads from `publication`, at `now`.
///
/// # Errors
///
/// `ACC_EXD_VERSION_EXPIRED` once `readable_until` has passed (EXD-4.7);
/// `ACC_EXD_SOURCE_UNAVAILABLE` for a source with no table (EXD-4.1) or an encrypted table
/// without its key (EXD-4.13); `ACC_EXD_PIN_KIND_UNSUPPORTED` for a table that is neither a
/// `live` `duckdb` table whose `physical` is its `name` nor a `DuckLake` table of a catalog this
/// version reads (EXD-2.4, EXD-4.1a, EXD-4.5, EXD-4.12), or one database name with several
/// locations (EXD-4.1).
pub fn sources_for(
    publication: &Publication,
    needed: &NeededTables<'_>,
    now: UtcTimestamp,
    keys: &dyn SourceKeys,
) -> Result<PublicationSources, ExecutionError> {
    if now > publication.readable_until {
        return Err(ExecutionError::VersionExpired);
    }
    let mut resolution = Resolution::default();
    for source in needed.sources {
        let table = PublishedTable::of_source(&publication.tables, source)
            .ok_or(ExecutionError::SourceUnavailable)?;
        resolution.add_needed(Placement::of(table, needed.data_source, keys)?)?;
    }
    if !needed.all_listed {
        let others: Vec<Placement<'_>> = publication
            .tables
            .iter()
            .filter(|table| !needed.sources.contains(&table.name))
            .filter_map(|table| Placement::of(table, needed.data_source, keys).ok())
            .collect();
        resolution.add_other_ducklake_tables(&others);
        resolution.add_other_live_tables(&others);
    }
    Ok(resolution.into_sources(&publication.id, needed.data_source))
}

/// The data source (LIM-9.1a) of the first relation of `needed` that has no table in
/// `publication`, or whose table lacks its key: the one for which [`sources_for`] gives
/// `ACC_EXD_SOURCE_UNAVAILABLE`.
pub fn unreadable_source(
    publication: &Publication,
    needed: &NeededTables<'_>,
    keys: &dyn SourceKeys,
) -> Option<String> {
    let is_unreadable = |source: &&String| {
        PublishedTable::of_source(&publication.tables, source).is_none_or(|table| {
            let placement = Placement::of(table, needed.data_source, keys);
            matches!(placement, Err(ExecutionError::SourceUnavailable))
        })
    };
    let source = needed.sources.iter().find(is_unreadable)?;
    Some(PublishedTable::data_source_of(source, needed.data_source).to_owned())
}

/// Where one table is read from and the name the SQL reads it by.
#[derive(Debug, Clone)]
struct Placement<'a> {
    /// The database name of EXD-4.1.
    database: &'a str,
    schema: &'a str,
    name: &'a str,
    table: &'a PublishedTable,
    /// The snapshot of its catalog, `None` for a `live` table.
    pinned: Option<PinnedSnapshot>,
    /// Its key, when it is encrypted.
    key: Option<SecretText>,
}

impl<'a> Placement<'a> {
    /// The placement of `table`, whose `name` has three parts, or two under the default database
    /// `data_source`. The key of an encrypted table is required as EXD-4.13 states, and handed to
    /// the engine only for a `live` file: the attach statement of a `DuckLake` catalog is that of
    /// EXD-4.5, which has no key.
    fn of(
        table: &'a PublishedTable,
        data_source: &'a str,
        keys: &dyn SourceKeys,
    ) -> Result<Self, ExecutionError> {
        let pinned = match (table.pin.kind, table.engine.as_str()) {
            (PinKind::Live, "duckdb") if table.physical == table.name => None,
            (PinKind::DucklakeSnapshot, "ducklake") => Some(pinned_snapshot(table)?),
            _ => return Err(ExecutionError::PinKindUnsupported),
        };
        let key = if table.encrypted {
            let key = keys.encryption_key(&table.physical);
            Some(key.ok_or(ExecutionError::SourceUnavailable)?)
        } else {
            None
        };
        let parts: Vec<&str> = table.name.split('.').collect();
        let (database, schema, name) = match parts.as_slice() {
            [catalog, schema, name] => (*catalog, *schema, *name),
            [schema, name] => (data_source, *schema, *name),
            _ => return Err(ExecutionError::SourceUnavailable),
        };
        Ok(Self {
            database,
            schema,
            name,
            table,
            pinned,
            key,
        })
    }

    /// The file of this `live` table, to attach.
    fn live_file(&self, required: bool) -> AttachedDatabase {
        AttachedDatabase {
            name: self.database.to_owned(),
            location: self.table.location.clone(),
            required,
            encryption_key: self.key.clone(),
        }
    }

    /// The name of this `DuckLake` table, to create.
    fn relation(&self, required: bool) -> NamedRelation {
        NamedRelation {
            database: self.database.to_owned(),
            schema: self.schema.to_owned(),
            name: self.name.to_owned(),
            physical: self.table.physical.clone(),
            required,
        }
    }
}

/// What is attached, by the database name of a `live` file and by the location of a catalog.
#[derive(Debug, Default)]
struct Resolution {
    databases: BTreeMap<String, AttachedDatabase>,
    catalogs: BTreeMap<String, AttachedCatalog>,
    /// The location the needed tables under each database name share (EXD-4.1).
    locations: BTreeMap<String, (PinKind, String)>,
}

impl Resolution {
    /// Adds a table the request needs.
    fn add_needed(&mut self, placement: Placement<'_>) -> Result<(), ExecutionError> {
        let read_from = (placement.table.pin.kind, placement.table.location.clone());
        let shared = self
            .locations
            .entry(placement.database.to_owned())
            .or_insert_with(|| read_from.clone());
        if *shared != read_from {
            return Err(ExecutionError::PinKindUnsupported);
        }
        let relation = placement.relation(true);
        match placement.pinned {
            None => {
                let file = placement.live_file(true);
                self.databases.entry(file.name.clone()).or_insert(file);
            }
            Some(pinned) => self
                .catalogs
                .entry(read_from.1.clone())
                .or_insert_with(|| AttachedCatalog {
                    location: read_from.1,
                    pinned,
                    relations: Vec::new(),
                })
                .relations
                .push(relation),
        }
        Ok(())
    }

    /// Adds the names of the other tables of the catalogs already needed (EXD-4.1b), except under
    /// the name of a `live` file.
    fn add_other_ducklake_tables(&mut self, others: &[Placement<'_>]) {
        for other in others.iter().filter(|other| other.pinned.is_some()) {
            if self.databases.contains_key(other.database) {
                continue;
            }
            if let Some(catalog) = self.catalogs.get_mut(&other.table.location) {
                catalog.relations.push(other.relation(false));
            }
        }
    }

    /// Adds the files of the other `live` tables under a database name that nothing else has, when
    /// all the tables under that name share one location (EXD-4.1a, decision 0081).
    fn add_other_live_tables(&mut self, others: &[Placement<'_>]) {
        let mut files: BTreeMap<&str, Option<AttachedDatabase>> = BTreeMap::new();
        for other in others {
            if self.has_name(other.database) {
                continue;
            }
            let file = other.live_file(false);
            let known = files
                .entry(other.database)
                .or_insert_with(|| Some(file.clone()));
            let shared = known
                .as_ref()
                .is_some_and(|known| known.location == file.location);
            if other.pinned.is_some() || !shared {
                *known = None;
            }
        }
        for file in files.into_values().flatten() {
            self.databases.insert(file.name.clone(), file);
        }
    }

    /// Whether something is read under the database name `database`.
    fn has_name(&self, database: &str) -> bool {
        self.databases.contains_key(database)
            || self
                .catalogs
                .values()
                .flat_map(|catalog| &catalog.relations)
                .any(|relation| relation.database == database)
    }

    /// The sources of `publication`, whose default database is `data_source` when it has it.
    fn into_sources(self, publication: &str, data_source: &str) -> PublicationSources {
        PublicationSources {
            publication: publication.to_owned(),
            default_database: self.has_name(data_source).then(|| data_source.to_owned()),
            databases: self.databases.into_values().collect(),
            catalogs: self.catalogs.into_values().collect(),
        }
    }
}
