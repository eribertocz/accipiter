//! The `DuckLake` catalogs of a publication: the forms 0.4.0 reads, the snapshot a catalog is
//! attached at, and the version guarantee checked before executing (EXD-2.4, EXD-4.4 to
//! EXD-4.6).
//!
//! Everything here is read from the pinned manifest alone: nothing queries the data store.

use std::collections::BTreeSet;

use crate::failure::ExecutionError;
use crate::plan::DataVersion;
use accipiter_ports::{PinKind, PublishedTable};

use crate::publication::{PinnedSnapshot, Publication};

/// The `engine` of a `DuckLake` catalog (MG-REQ-0254.8).
const ENGINE: &str = "ducklake";
/// The prefix of the attach string of a `DuckLake` metadata catalog.
const PREFIX: &str = "ducklake:";
/// The prefix, after [`PREFIX`], of a metadata catalog in a `SQLite` file (EXD-2.4).
const SQLITE: &str = "sqlite:";
/// The prefix, after [`PREFIX`], of a metadata catalog 0.4.0 does not read: `PostgreSQL`
/// (EXD-2.4).
const POSTGRES: &str = "postgres:";
/// What marks a remote location (EXD-2.4).
const REMOTE: &str = "://";

/// The `period` of a version of a whole table (Menura PLN-3.3).
const WHOLE_TABLE: &str = "*";

/// The format of the metadata file of a `DuckLake` catalog (EXD-2.4).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum MetadataFormat {
    /// A `DuckDB` database file, `ducklake:<file>` (Mergus profile `local`).
    DuckDb,
    /// A `SQLite` database file, `ducklake:sqlite:<file>` (Mergus profile `shared`).
    Sqlite,
}

/// The metadata file named by the attach string `location`, `ducklake:<file>` or
/// `ducklake:sqlite:<file>`, with its format; `None` when `location` is not a `DuckLake`
/// attach string.
#[must_use]
pub fn metadata_file(location: &str) -> Option<(&str, MetadataFormat)> {
    let file = location.strip_prefix(PREFIX)?;
    Some(
        file.strip_prefix(SQLITE)
            .map_or((file, MetadataFormat::DuckDb), |file| {
                (file, MetadataFormat::Sqlite)
            }),
    )
}

/// The snapshot the catalog of the `DuckLake` table `table` is attached at (EXD-4.5).
///
/// # Errors
///
/// [`ExecutionError::PinKindUnsupported`] when the table has no catalog, its `location` is not
/// that of its catalog, the catalog is not of a form 0.4.0 reads (EXD-2.4), or its
/// `snapshot_id` is not a decimal integer.
pub fn pinned_snapshot(table: &PublishedTable) -> Result<PinnedSnapshot, ExecutionError> {
    let unsupported = ExecutionError::PinKindUnsupported;
    let catalog = table.catalog.as_ref().ok_or(unsupported.clone())?;
    let readable = catalog.engine == ENGINE
        && catalog.location == table.location
        && is_local_file_catalog(&catalog.location)
        && catalog
            .data_path
            .as_deref()
            .is_none_or(|data_path| !data_path.contains(REMOTE));
    if !readable {
        return Err(unsupported);
    }
    let snapshot_id = decimal_integer(&catalog.snapshot_id).ok_or(unsupported)?;
    Ok(PinnedSnapshot {
        snapshot_id,
        data_path: catalog.data_path.clone(),
    })
}

/// Whether `location` is `ducklake:<file>` or `ducklake:sqlite:<file>` with a local `<file>`
/// (EXD-2.4).
fn is_local_file_catalog(location: &str) -> bool {
    metadata_file(location).is_some_and(|(file, format)| {
        !file.is_empty()
            && !file.contains(REMOTE)
            && (format == MetadataFormat::Sqlite || !file.starts_with(POSTGRES))
    })
}

/// `text` as an integer when it is only decimal digits (MG-REQ-0253.7).
fn decimal_integer(text: &str) -> Option<u64> {
    if text.is_empty() || !text.bytes().all(|byte| byte.is_ascii_digit()) {
        return None;
    }
    text.parse().ok()
}

/// The version guarantee (`REXE-04`, EXD-4.6), checked with the pinned manifest only: the
/// `pin.snapshot_id` of each needed `DuckLake` table equals the `snapshot_id` of its catalog,
/// the one it is attached at; and each version of `data_versions` given for a `DuckLake` table
/// holds, as [`holds`] states. A plan whose `data_versions` is `null` is tied to no version
/// (Menura EXE-7.3).
///
/// # Errors
///
/// [`ExecutionError::VersionMismatch`] when anything does not match.
pub fn check_versions(
    publication: &Publication,
    sources: &BTreeSet<String>,
    data_versions: Option<&[DataVersion]>,
) -> Result<(), ExecutionError> {
    let pinned_table = |source: &str| {
        PublishedTable::of_source(&publication.tables, source)
            .filter(|table| table.pin.kind == PinKind::DucklakeSnapshot)
    };
    for table in sources.iter().filter_map(|source| pinned_table(source)) {
        let catalog_snapshot = table.catalog.as_ref().map(|catalog| &catalog.snapshot_id);
        let snapshot = table.pin.snapshot_id.as_ref();
        if snapshot.is_none() || snapshot != catalog_snapshot {
            return Err(ExecutionError::VersionMismatch);
        }
    }
    for version in data_versions.unwrap_or_default() {
        if let Some(table) = pinned_table(&version.source)
            && !holds(version, table)
        {
            return Err(ExecutionError::VersionMismatch);
        }
    }
    Ok(())
}

/// Whether `version` is a version the manifest of `table` states (EXD-4.6): for the whole table,
/// its `data_token` (MG-REQ-0218.1), and a table without one matches none; for a named period, of
/// a partitioned table or of a summary, the catalog version in which that period last changed
/// (MG-REQ-0218.3, MG-REQ-0237.8), a decimal integer not greater than the `snapshot_id` of the
/// catalog.
fn holds(version: &DataVersion, table: &PublishedTable) -> bool {
    let snapshot = version.version.snapshot.as_str();
    if version.period == WHOLE_TABLE {
        return table.version() == Some(snapshot);
    }
    let catalog = table
        .catalog
        .as_ref()
        .and_then(|catalog| decimal_integer(&catalog.snapshot_id));
    decimal_integer(snapshot)
        .zip(catalog)
        .is_some_and(|(changed, catalog)| changed <= catalog)
}

#[cfg(test)]
mod tests;
