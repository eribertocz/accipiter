//! What stays attached to the engine of a worker process: the files and the catalogs of one
//! publication, and the names the SQL reads the tables of a `DuckLake` catalog by (EXD-4.1b,
//! EXD-4.8).
//!
//! Mergus stores a table under its `physical`, one identifier with dots, in the default schema
//! of the catalog. The catalog is attached under a name of its own, and each database name of
//! EXD-4.1 is a database in memory with one view per table, `SELECT *` over the physical table
//! and nothing else. A name is created once and kept while its catalog stays attached; both are
//! detached together, also after a failure. The names are written as quoted identifiers, and
//! nothing of a request enters these statements (EXD-5.1).

use std::collections::BTreeSet;

use duckdb::Connection;

use crate::engine_error::{classify_catalog_error, classify_engine_error};
use crate::messages::QueryFailure;
use crate::publication::{NamedRelation, PublicationSources};
use crate::sources::{attach_catalog, attach_file, identifier};

/// The name of the in-memory working database (EXD-3.6).
const WORKING_DATABASE: &str = "memory";
/// The default schema of a `DuckLake` catalog, which holds the tables of Mergus (EXD-4.1b).
const CATALOG_SCHEMA: &str = "main";

/// What is attached to one connection.
#[derive(Debug, Default)]
pub struct Attachment {
    /// The sources of the last request served; `None` when nothing is attached, or when what is
    /// attached must be detached before anything else is read.
    sources: Option<PublicationSources>,
    /// Every database attached or tried, in the order to detach them: the names, then the files
    /// and the catalogs they read.
    names: BTreeSet<String>,
    files: BTreeSet<String>,
    /// The schemas and the views created.
    schemas: BTreeSet<(String, String)>,
    relations: BTreeSet<(String, String, String)>,
    /// The relations no request needed whose table the catalog does not hold.
    omitted: BTreeSet<NamedRelation>,
}

impl Attachment {
    /// Whether a pinned catalog is attached.
    #[must_use]
    pub fn has_catalog(&self) -> bool {
        self.sources
            .as_ref()
            .is_some_and(|sources| !sources.catalogs.is_empty())
    }

    /// Attaches what `sources` names, and creates the names its catalogs lack. What is attached
    /// for the same publication, files and catalogs is kept with its names, unless `sources` lacks
    /// one of their databases; anything else is detached first (EXD-4.8). On a failure nothing
    /// stays attached.
    ///
    /// # Errors
    ///
    /// [`QueryFailure::SourceEngineMismatch`] when a file is not of its declared type
    /// (EXD-4.10), [`QueryFailure::VersionExpired`] when the pinned snapshot of a catalog does
    /// not exist (EXD-4.7), and [`QueryFailure::SourceUnavailable`] when a file cannot be read or
    /// attached, or a needed table is not in its catalog (EXD-6.7, EXD-4.1b, EXD-4.13).
    pub fn attach(
        &mut self,
        connection: &Connection,
        sources: &PublicationSources,
    ) -> Result<(), QueryFailure> {
        if self.sources.as_ref() == Some(sources) {
            return Ok(());
        }
        let kept = self
            .sources
            .as_ref()
            .is_some_and(|attached| shares_attachments(attached, sources));
        if !kept {
            self.detach(connection)?;
        }
        let outcome = self.extend(connection, sources, kept);
        match outcome {
            Ok(()) => self.sources = Some(sources.clone()),
            Err(_) => {
                let _ = self.detach(connection);
            }
        }
        outcome
    }

    /// Attaches the files and the catalogs of `sources`, unless they are `kept`, then creates the
    /// names it lacks and sets the default database.
    fn extend(
        &mut self,
        connection: &Connection,
        sources: &PublicationSources,
        kept: bool,
    ) -> Result<(), QueryFailure> {
        if !kept {
            for database in &sources.databases {
                match attach_file(connection, database) {
                    Ok(()) => {
                        self.files.insert(database.name.clone());
                    }
                    Err(failure) if database.required => {
                        return Err(failure.of_source(Some(&database.name)));
                    }
                    Err(_) => {}
                }
            }
            for (position, catalog) in sources.catalogs.iter().enumerate() {
                let name = catalog_name(position);
                attach_catalog(connection, catalog, &name)
                    .map_err(|failure| failure.of_source(catalog.needed_by()))?;
                self.files.insert(name);
            }
        }
        for (position, catalog) in sources.catalogs.iter().enumerate() {
            for relation in &catalog.relations {
                self.name_relation(connection, relation, &catalog_name(position))?;
            }
        }
        let default = sources
            .default_database
            .as_deref()
            .filter(|name| self.names.contains(*name) || self.files.contains(*name));
        make_default(connection, default.unwrap_or(WORKING_DATABASE))
    }

    /// Creates the name `relation` over its table in the catalog attached as `catalog`, unless it
    /// exists. A name no request needs is left out when its table cannot be read.
    fn name_relation(
        &mut self,
        connection: &Connection,
        relation: &NamedRelation,
        catalog: &str,
    ) -> Result<(), QueryFailure> {
        let key = (
            relation.database.clone(),
            relation.schema.clone(),
            relation.name.clone(),
        );
        if self.relations.contains(&key) || self.omitted.contains(relation) {
            return Ok(());
        }
        match self.create(connection, relation, catalog) {
            Ok(()) => {
                self.relations.insert(key);
                Ok(())
            }
            Err(QueryFailure::SourceUnavailable(_)) if !relation.required => {
                self.omitted.insert(relation.clone());
                Ok(())
            }
            Err(failure) => Err(failure.of_source(Some(&relation.database))),
        }
    }

    /// Creates the view of `relation`, with its database and its schema when they do not exist.
    fn create(
        &mut self,
        connection: &Connection,
        relation: &NamedRelation,
        catalog: &str,
    ) -> Result<(), QueryFailure> {
        let run = |sql: &str| {
            connection
                .execute_batch(sql)
                .map_err(|error| naming_failure(&error.to_string()))
        };
        if !self.names.contains(&relation.database) {
            run(&database_statement(relation))?;
            self.names.insert(relation.database.clone());
        }
        let schema = (relation.database.clone(), relation.schema.clone());
        if !self.schemas.contains(&schema) {
            run(&schema_statement(relation))?;
            self.schemas.insert(schema);
        }
        run(&view_statement(relation, catalog))
    }

    /// Detaches everything, the names before what they read, once the working database is the
    /// default again (EXD-4.8). What a failure leaves attached is detached by the next call.
    fn detach(&mut self, connection: &Connection) -> Result<(), QueryFailure> {
        self.sources = None;
        make_default(connection, WORKING_DATABASE)?;
        for name in self.names.iter().chain(&self.files) {
            connection
                .execute_batch(&format!("DETACH DATABASE IF EXISTS {}", identifier(name)))
                .map_err(|_| QueryFailure::SourceUnavailable(None))?;
        }
        *self = Self::default();
        Ok(())
    }
}

/// Whether what is attached for `attached` serves `wanted`: one publication, the same files and
/// catalogs, and no database name that `wanted` lacks. A name left from an earlier request could
/// be read as the first part of a source of two parts, whose schema has that name (EXD-4.1).
fn shares_attachments(attached: &PublicationSources, wanted: &PublicationSources) -> bool {
    attached.publication == wanted.publication
        && attached.databases == wanted.databases
        && attached.catalogs.len() == wanted.catalogs.len()
        && attached
            .catalogs
            .iter()
            .zip(&wanted.catalogs)
            .all(|(left, right)| left.location == right.location && left.pinned == right.pinned)
        && database_names(attached).is_subset(&database_names(wanted))
}

/// The database names of the relations of `sources`.
fn database_names(sources: &PublicationSources) -> BTreeSet<&str> {
    let relations = sources
        .catalogs
        .iter()
        .flat_map(|catalog| &catalog.relations);
    relations
        .map(|relation| relation.database.as_str())
        .collect()
}

/// The name the catalog at `position` is attached under. It holds dots, so no part of a `source`
/// can be it (EXD-4.1b).
fn catalog_name(position: usize) -> String {
    format!("accipiter.catalog.{position}")
}

/// Makes `database` the default database of the connection (EXD-4.1).
fn make_default(connection: &Connection, database: &str) -> Result<(), QueryFailure> {
    connection
        .execute_batch(&format!("USE {}", identifier(database)))
        .map_err(|_| QueryFailure::SourceUnavailable(None))
}

/// The failure of a statement that names a relation, whose message is `message`: an interrupted
/// or exhausted engine is itself, and says nothing of the table; otherwise the table cannot be
/// read (EXD-4.1b), or its version no longer exists (EXD-4.7).
fn naming_failure(message: &str) -> QueryFailure {
    match classify_engine_error(message) {
        failure @ (QueryFailure::Interrupted | QueryFailure::ResourcesExceeded { .. }) => failure,
        _ => classify_catalog_error(message),
    }
}

/// The database in memory of the database name of `relation`.
fn database_statement(relation: &NamedRelation) -> String {
    format!("ATTACH ':memory:' AS {}", identifier(&relation.database))
}

/// The schema of `relation`. The engine creates `main` with the database.
fn schema_statement(relation: &NamedRelation) -> String {
    format!(
        "CREATE SCHEMA IF NOT EXISTS {}.{}",
        identifier(&relation.database),
        identifier(&relation.schema)
    )
}

/// The view of `relation` over its table in the catalog attached as `catalog`.
fn view_statement(relation: &NamedRelation, catalog: &str) -> String {
    format!(
        "CREATE VIEW {}.{}.{} AS SELECT * FROM {}.{}.{}",
        identifier(&relation.database),
        identifier(&relation.schema),
        identifier(&relation.name),
        identifier(catalog),
        identifier(CATALOG_SCHEMA),
        identifier(&relation.physical)
    )
}

#[cfg(test)]
mod tests;
