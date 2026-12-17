//! The `DuckDB` engine of one process: compiled into the binary (EXD-2.1), checked for its
//! version (EXD-2.2), and prepared in the order of EXD-3.2 on an in-memory database in which
//! nothing is created (EXD-3.6).

use std::fs::{self, File};
use std::io;
use std::path::Path;
use std::sync::Arc;

use arrow::array::RecordBatch;
use duckdb::{Config, Connection, InterruptHandle, params_from_iter};

use crate::embedded::WriteFailure;
use crate::engine_error::{classify_engine_error, classify_pinned_read_error};
use crate::extension_directory;
use crate::messages::{QueryFailure, WorkerQuery};
use crate::parameters::bound_values;
use crate::preparation::{Preparation, Step};
use crate::publication::PublicationSources;
use crate::sources::{attach_all, detach_all};
use crate::statement::check_single_read_query;

/// The version of the engine compiled into this build, as the engine reports it (EXD-2.1,
/// EXD-2.2): that of the `duckdb` release Menura pins (TEC-3).
pub const EXPECTED_ENGINE_VERSION: &str = "v2.0.1";

/// The one statement that reads the time-zone names of the engine (SES-3.3, EXD-2.5). It is
/// fixed: no request ever reaches it.
const TIME_ZONE_NAMES: &str = "SELECT name FROM pg_timezone_names() ORDER BY name";

/// Why an engine could not be opened.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum OpenFailure {
    /// The engine is not the expected version; it carries the version it reports (EXD-2.2).
    EngineVersion(String),
    /// An extension embedded in the binary does not have its pinned SHA-256 once written: like
    /// another engine version, the worker does not start (`ACC_EXD_ENGINE_VERSION`, EXD-2.4).
    ExtensionHash,
    /// The engine could not be opened or a step of its preparation failed (EXD-3).
    Preparation,
}

/// A prepared engine.
pub struct Engine {
    connection: Connection,
    attached: Option<PublicationSources>,
    /// The extension files the engine loaded, held open with a shared lock while the process
    /// lives, so that no sweep removes them (EXD-3.5a).
    held_extensions: Vec<File>,
}

impl std::fmt::Debug for Engine {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.debug_struct("Engine").finish_non_exhaustive()
    }
}

impl Engine {
    /// Opens an in-memory engine with the settings of `preparation`, checks that its version is
    /// `expected_version`, then prepares it in the order of EXD-3.2.
    ///
    /// # Errors
    ///
    /// [`OpenFailure`] when the version is another one or a step fails.
    pub fn open(preparation: &Preparation, expected_version: &str) -> Result<Self, OpenFailure> {
        let config = preparation
            .opening_settings()
            .into_iter()
            .try_fold(Config::default(), |config, (name, value)| {
                config.with(name, &value)
            })
            .map_err(|_| OpenFailure::Preparation)?;
        let connection =
            Connection::open_in_memory_with_flags(config).map_err(|_| OpenFailure::Preparation)?;
        let mut engine = Self {
            connection,
            attached: None,
            held_extensions: Vec::new(),
        };
        let version = engine.version().map_err(|_| OpenFailure::Preparation)?;
        if version != expected_version {
            return Err(OpenFailure::EngineVersion(version));
        }
        let extension_directory =
            extension_directory::of_process(preparation.extension_root(), std::process::id());
        create_extension_directory(&extension_directory)?;
        for step in preparation.steps() {
            engine.run(&step, &extension_directory)?;
        }
        Ok(engine)
    }

    /// Runs one step of EXD-3.2 (see [`statement`]). The file of an embedded extension stays
    /// in `extension_directory`, held open while the process lives (EXD-3.5a).
    fn run(&mut self, step: &Step, extension_directory: &Path) -> Result<(), OpenFailure> {
        let sql = statement(step, extension_directory)?;
        self.connection
            .execute_batch(&sql)
            .map_err(|_| OpenFailure::Preparation)?;
        if let Step::LoadEmbedded(extension) = step {
            let held = extension_directory::hold(&extension.path_in(extension_directory))
                .map_err(|_| OpenFailure::Preparation)?;
            self.held_extensions.push(held);
        }
        Ok(())
    }

    /// The version the engine reports.
    ///
    /// # Errors
    ///
    /// The error of the engine.
    pub fn version(&self) -> duckdb::Result<String> {
        self.connection
            .query_row("SELECT library_version FROM pragma_version()", [], |row| {
                row.get(0)
            })
    }

    /// The IANA names of the time-zone data of the engine, that of its `icu` extension: the
    /// column `name` of `pg_timezone_names()`, in byte order (SES-3.3, EXD-2.5).
    ///
    /// # Errors
    ///
    /// The error of the engine.
    pub fn time_zone_names(&self) -> duckdb::Result<Vec<String>> {
        let mut statement = self.connection.prepare(TIME_ZONE_NAMES)?;
        let names = statement.query_map([], |row| row.get(0))?;
        names.collect()
    }

    /// A handle that interrupts the query being executed, from another thread (EXD-6.3).
    #[must_use]
    pub fn interrupt_handle(&self) -> Arc<InterruptHandle> {
        self.connection.interrupt_handle()
    }

    /// Executes `query` and hands each Arrow batch of its result to `deliver`, in order, as the
    /// engine produces it (EXD-5.4).
    ///
    /// The SQL is checked to be a single read query (EXD-5.7), the parameters are converted
    /// (EXD-5.2, EXD-5.3), the databases of the publication are attached (EXD-4), and the SQL
    /// is prepared as it is, its parameters bound by position (EXD-5.1).
    ///
    /// # Errors
    ///
    /// [`ExecutionStop::Failed`] with the reason of EXD-4 to EXD-6, and the error of `deliver`,
    /// which stops the execution.
    pub fn execute<E>(
        &mut self,
        query: &WorkerQuery,
        deliver: &mut impl FnMut(RecordBatch) -> Result<(), E>,
    ) -> Result<(), ExecutionStop<E>> {
        let failed = ExecutionStop::Failed;
        check_single_read_query(&query.sql).map_err(|_| failed(QueryFailure::NotAQuery))?;
        let values =
            bound_values(&query.parameters).map_err(|_| failed(QueryFailure::ParameterType))?;
        self.attach(&query.publication).map_err(failed)?;
        let mut statement = self
            .connection
            .prepare(&query.sql)
            .map_err(|error| failed(self.classify(&error)))?;
        let batches = statement
            .stream_arrow(params_from_iter(values))
            .map_err(|error| failed(self.classify(&error)))?;
        for batch in batches {
            let batch = batch.map_err(|error| failed(self.classify(&error)))?;
            deliver(batch).map_err(ExecutionStop::Delivery)?;
        }
        Ok(())
    }

    /// Attaches the databases of `sources`, unless they are those attached already (EXD-4.8).
    fn attach(&mut self, sources: &PublicationSources) -> Result<(), QueryFailure> {
        if self.attached.as_ref() == Some(sources) {
            return Ok(());
        }
        if let Some(attached) = self.attached.take() {
            detach_all(&self.connection, &attached)?;
        }
        attach_all(&self.connection, sources)?;
        self.attached = Some(sources.clone());
        Ok(())
    }

    /// The reason of an error of the engine (EXD-4.7, EXD-6.4, EXD-6.5), checking after an
    /// exhaustion of resources whether the engine still answers.
    fn classify(&self, error: &duckdb::Error) -> QueryFailure {
        let message = error.to_string();
        let pinned = self.attached.as_ref().is_some_and(|attached| {
            attached
                .databases
                .iter()
                .any(|database| database.pinned.is_some())
        });
        if let Some(failure) = pinned
            .then(|| classify_pinned_read_error(&message))
            .flatten()
        {
            return failure;
        }
        match classify_engine_error(&message) {
            QueryFailure::ResourcesExceeded { .. } => QueryFailure::ResourcesExceeded {
                healthy: self.connection.execute_batch("SELECT 1").is_ok(),
            },
            failure => failure,
        }
    }

    /// The connection, for the tests of the preparation.
    #[cfg(test)]
    pub(crate) const fn connection(&self) -> &Connection {
        &self.connection
    }
}

/// Why an execution stopped before its end.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ExecutionStop<E> {
    /// The query failed.
    Failed(QueryFailure),
    /// The batches could not be delivered.
    Delivery(E),
}

/// Creates the extension directory of this process inside the private directory that holds
/// them (EXD-3.5a). One left by an earlier process with the same identifier is reused.
fn create_extension_directory(directory: &Path) -> Result<(), OpenFailure> {
    match fs::create_dir(directory) {
        Err(error) if error.kind() != io::ErrorKind::AlreadyExists => Err(OpenFailure::Preparation),
        _ => Ok(()),
    }
}

/// The statement of one step of EXD-3.2. An embedded extension is first written to
/// `extension_directory` and checked against its pinned SHA-256, then loaded from that file
/// (EXD-2.4, EXD-3.5a). Only the directories of the configuration and that file enter the text,
/// as string literals; no value of a request ever does (REC-1.3, EXD-5.1).
fn statement(step: &Step, extension_directory: &Path) -> Result<String, OpenFailure> {
    Ok(match step {
        Step::Load(name) => format!("LOAD {name}"),
        Step::LoadEmbedded(extension) => {
            let path =
                extension
                    .write_checked(extension_directory)
                    .map_err(|failure| match failure {
                        WriteFailure::Hash => OpenFailure::ExtensionHash,
                        WriteFailure::Io => OpenFailure::Preparation,
                    })?;
            format!("LOAD {}", literal(&path.to_string_lossy()))
        }
        Step::AllowDirectories(directories) => {
            let list: Vec<String> = directories.iter().map(|path| literal(path)).collect();
            format!("SET allowed_directories = [{}]", list.join(", "))
        }
        Step::DisableExternalAccess => "SET enable_external_access = false".to_owned(),
        Step::LockConfiguration => "SET lock_configuration = true".to_owned(),
    })
}

/// `text` as an SQL string literal: between single quotes, each single quote doubled.
pub(crate) fn literal(text: &str) -> String {
    format!("'{}'", text.replace('\'', "''"))
}

#[cfg(test)]
mod tests;
