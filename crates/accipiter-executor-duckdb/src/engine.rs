//! The `DuckDB` engine of one process: compiled into the binary (EXD-2.1), checked for its
//! version (EXD-2.2), and prepared in the order of EXD-3.2 on an in-memory database in which
//! nothing is created (EXD-3.6).

use arrow::array::RecordBatch;
use duckdb::{Config, Connection};

use crate::messages::QueryFailure;
use crate::preparation::{Preparation, Step};

/// The version of the engine compiled into this build, as the engine reports it (EXD-2.1,
/// EXD-2.2): that of the `duckdb` release Menura pins (TEC-3).
pub const EXPECTED_ENGINE_VERSION: &str = "v2.0.0";

/// Why an engine could not be opened.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum OpenFailure {
    /// The engine is not the expected version; it carries the version it reports (EXD-2.2).
    EngineVersion(String),
    /// The engine could not be opened or a step of its preparation failed (EXD-3).
    Preparation,
}

/// A prepared engine.
pub struct Engine {
    connection: Connection,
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
        let engine = Self { connection };
        let version = engine.version().map_err(|_| OpenFailure::Preparation)?;
        if version != expected_version {
            return Err(OpenFailure::EngineVersion(version));
        }
        for step in preparation.steps() {
            engine
                .connection
                .execute_batch(&statement(&step))
                .map_err(|_| OpenFailure::Preparation)?;
        }
        Ok(engine)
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

    /// Executes `sql` with no parameter and hands each Arrow batch of the result to `deliver`,
    /// in order.
    ///
    /// # Errors
    ///
    /// [`QueryFailure::Engine`] when the engine fails, and the error of `deliver`, which stops
    /// the execution.
    pub fn execute<E>(
        &self,
        sql: &str,
        deliver: &mut impl FnMut(RecordBatch) -> Result<(), E>,
    ) -> Result<(), ExecutionStop<E>> {
        let mut statement = self
            .connection
            .prepare(sql)
            .map_err(|_| ExecutionStop::Failed(QueryFailure::Engine))?;
        let batches = statement
            .query_arrow([])
            .map_err(|_| ExecutionStop::Failed(QueryFailure::Engine))?;
        for batch in batches {
            deliver(batch).map_err(ExecutionStop::Delivery)?;
        }
        Ok(())
    }

    /// The connection, for the tests of the preparation.
    #[cfg(test)]
    pub(crate) const fn connection(&self) -> &Connection {
        &self.connection
    }
}

/// Why an execution stopped before its end.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ExecutionStop<E> {
    /// The query failed.
    Failed(QueryFailure),
    /// The batches could not be delivered.
    Delivery(E),
}

/// The statement of one step of EXD-3.2. Only the directories of the configuration enter its
/// text, as string literals; no value of a request ever does (REC-1.3, EXD-5.1).
fn statement(step: &Step) -> String {
    match step {
        Step::Load(name) => format!("LOAD {name}"),
        Step::AllowDirectories(directories) => {
            let list: Vec<String> = directories.iter().map(|path| literal(path)).collect();
            format!("SET allowed_directories = [{}]", list.join(", "))
        }
        Step::DisableExternalAccess => "SET enable_external_access = false".to_owned(),
        Step::LockConfiguration => "SET lock_configuration = true".to_owned(),
    }
}

/// `text` as an SQL string literal: between single quotes, each single quote doubled.
fn literal(text: &str) -> String {
    format!("'{}'", text.replace('\'', "''"))
}

#[cfg(test)]
mod tests;
