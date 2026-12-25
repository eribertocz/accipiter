//! Attaching the databases of a publication to the engine of a worker process, read-only and
//! one by one: a file of `live` tables under its name of EXD-4.1, a `DuckLake` catalog pinned to
//! the snapshot of the publication (EXD-4.2, EXD-4.4, EXD-4.5, EXD-4.9, EXD-4.10, EXD-4.13).
//!
//! Only the location, the name, the snapshot, the data path and the key of a source enter these
//! statements, as literals, a decimal integer and a quoted identifier; no value of a request
//! does (EXD-5.1). The key is handed to the engine inside the statement, in memory, and never
//! written anywhere else (EXD-4.3).

use std::collections::BTreeSet;
use std::fs::File;
use std::io::Read;

use duckdb::Connection;

use crate::ducklake::{MetadataFormat, metadata_file, pinned_snapshot};
use crate::engine::literal;
use crate::engine_error::classify_catalog_error;
use crate::failure::ExecutionError;
use crate::messages::QueryFailure;
use accipiter_ports::{PinKind, PublishedTable};

use crate::publication::{AttachedCatalog, AttachedDatabase, Publication, TableName};

/// Where a `DuckDB` database file has its magic bytes.
const MAGIC_OFFSET: usize = 8;
/// The magic bytes of a `DuckDB` database file.
const MAGIC: &[u8; 4] = b"DUCK";
/// The header a `SQLite` database file starts with.
const SQLITE_HEADER: &[u8; 16] = b"SQLite format 3\0";

/// Attaches the file of `database` read-only under its name (EXD-4.1a, EXD-4.2).
///
/// # Errors
///
/// [`QueryFailure::SourceEngineMismatch`] when it is not a `DuckDB` database (EXD-4.10), and
/// [`QueryFailure::SourceUnavailable`] when it cannot be read or attached (EXD-6.7, EXD-4.13).
pub fn attach_file(
    connection: &Connection,
    database: &AttachedDatabase,
) -> Result<(), QueryFailure> {
    check_engine(&database.location, MetadataFormat::DuckDb)?;
    connection
        .execute_batch(&file_statement(database))
        .map_err(|_| QueryFailure::SourceUnavailable(None))
}

/// Attaches `catalog` read-only under `name`, at its pinned snapshot (EXD-4.4, EXD-4.5).
///
/// # Errors
///
/// [`QueryFailure::SourceEngineMismatch`] when its metadata file is not of the format its attach
/// string names (EXD-4.10), [`QueryFailure::VersionExpired`] when the snapshot does not exist
/// (EXD-4.7), and [`QueryFailure::SourceUnavailable`] when it cannot be read or attached
/// (EXD-6.7).
pub fn attach_catalog(
    connection: &Connection,
    catalog: &AttachedCatalog,
    name: &str,
) -> Result<(), QueryFailure> {
    let (file, format) =
        metadata_file(&catalog.location).ok_or(QueryFailure::SourceUnavailable(None))?;
    check_engine(file, format)?;
    connection
        .execute_batch(&catalog_statement(catalog, name))
        .map_err(|error| classify_catalog_error(&error.to_string()))
}

/// Checks, reading only, that the data source `name` can be read in `publication`: it has at
/// least one table this version reads, and the file of each of its tables, that of the metadata
/// for a `DuckLake` table, is a database of its format that can be read (EXD-4.1, EXD-4.1a,
/// EXD-4.5, EXD-4.10). The check of `accipiter check --connect` (ADM-2.4a): nothing is attached
/// and nothing is written.
///
/// `name` is the first part of the three-part names of its tables, or the `data_source` of the
/// plans (EXD-4.11). A two-part table belongs to every source, since it is read from the
/// database the plan's `data_source` names. When no table has `name` as its first part, it can
/// only be that `data_source`, which the manifest does not relate to its tables: every `DuckLake`
/// table is then checked, as Mergus names them with three parts under another name than its
/// `data_source`.
///
/// # Errors
///
/// [`ExecutionError::SourceUnavailable`] when the source has no such table or a file cannot be
/// read as a database of its format.
pub fn check_source(publication: &Publication, name: &str) -> Result<(), ExecutionError> {
    let is_first_part = publication
        .tables
        .iter()
        .filter_map(|table| TableName::read(&table.name))
        .any(|table| table.database.as_deref() == Some(name));
    let files: BTreeSet<(&str, MetadataFormat)> = publication
        .tables
        .iter()
        .filter_map(|table| Some((table, file_to_check(table)?)))
        .filter(|(table, _)| match TableName::read(&table.name) {
            Some(TableName {
                database: Some(first),
                ..
            }) if is_first_part => first == name,
            Some(TableName {
                database: Some(_), ..
            }) => table.pin.kind == PinKind::DucklakeSnapshot,
            Some(TableName { database: None, .. }) => true,
            None => false,
        })
        .map(|(_, file)| file)
        .collect();
    if files.is_empty() {
        return Err(ExecutionError::SourceUnavailable);
    }
    files
        .into_iter()
        .try_for_each(|(location, format)| check_engine(location, format))
        .map_err(|_| ExecutionError::SourceUnavailable)
}

/// The file `table` is read from, with its format, or `None` when this version cannot read the
/// table (EXD-4.1a, EXD-4.5).
fn file_to_check(table: &PublishedTable) -> Option<(&str, MetadataFormat)> {
    match (table.pin.kind, table.engine.as_str()) {
        (PinKind::Live, "duckdb") if table.physical == table.name => {
            Some((table.location.as_str(), MetadataFormat::DuckDb))
        }
        (PinKind::DucklakeSnapshot, "ducklake") => {
            pinned_snapshot(table).ok()?;
            metadata_file(&table.location)
        }
        _ => None,
    }
}

/// Checks that the file at `location` is a database of `format` before it is read
/// (EXD-4.10).
fn check_engine(location: &str, format: MetadataFormat) -> Result<(), QueryFailure> {
    let mut header = [0_u8; SQLITE_HEADER.len()];
    let length = match format {
        MetadataFormat::DuckDb => MAGIC_OFFSET + MAGIC.len(),
        MetadataFormat::Sqlite => SQLITE_HEADER.len(),
    };
    let read = header
        .get_mut(..length)
        .ok_or(QueryFailure::SourceUnavailable(None))?;
    File::open(location)
        .and_then(|mut file| file.read_exact(read))
        .map_err(|_| QueryFailure::SourceUnavailable(None))?;
    let matches = match format {
        MetadataFormat::DuckDb => header.get(MAGIC_OFFSET..length) == Some(MAGIC.as_slice()),
        MetadataFormat::Sqlite => &header == SQLITE_HEADER,
    };
    if matches {
        Ok(())
    } else {
        Err(QueryFailure::SourceEngineMismatch)
    }
}

/// `ATTACH '<location>' AS "<name>" (READ_ONLY[, ENCRYPTION_KEY '<key>'])` (EXD-4.2,
/// EXD-4.13).
fn file_statement(database: &AttachedDatabase) -> String {
    format!(
        "ATTACH {} AS {} (READ_ONLY{})",
        literal(&database.location),
        identifier(&database.name),
        key_option(database)
    )
}

/// `ATTACH '<location>' AS "<name>" (READ_ONLY, SNAPSHOT_VERSION <snapshot_id>[, DATA_PATH
/// '<data_path>'])` (EXD-4.4, EXD-4.5).
fn catalog_statement(catalog: &AttachedCatalog, name: &str) -> String {
    let pinned = &catalog.pinned;
    let data_path = pinned
        .data_path
        .as_ref()
        .map_or_else(String::new, |path| format!(", DATA_PATH {}", literal(path)));
    format!(
        "ATTACH {} AS {} (READ_ONLY, SNAPSHOT_VERSION {}{data_path})",
        literal(&catalog.location),
        identifier(name),
        pinned.snapshot_id
    )
}

/// `, ENCRYPTION_KEY '<key>'` for an encrypted file, and nothing otherwise (EXD-4.13).
fn key_option(database: &AttachedDatabase) -> String {
    database
        .encryption_key
        .as_ref()
        .map_or_else(String::new, |key| {
            format!(", ENCRYPTION_KEY {}", literal(key.expose()))
        })
}

/// `name` as a quoted identifier: between double quotes, each double quote doubled.
pub fn identifier(name: &str) -> String {
    format!("\"{}\"", name.replace('"', "\"\""))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::secret::SecretText;

    fn table(name: &str, location: &str) -> accipiter_ports::PublishedTable {
        accipiter_ports::PublishedTable::live(
            name.to_owned(),
            "duckdb".to_owned(),
            location.to_owned(),
        )
    }

    #[test]
    fn adm_2_4a_a_data_source_is_checked_by_reading_its_files_only() {
        let directory =
            std::env::temp_dir().join(format!("accipiter-check-source-{}", std::process::id()));
        std::fs::create_dir_all(&directory).unwrap();
        let database = directory.join("gold.duckdb");
        std::fs::write(&database, b"01234567DUCK").unwrap();
        let other = directory.join("other.bin");
        std::fs::write(&other, b"01234567NOPE").unwrap();
        let location = database.to_string_lossy().into_owned();
        let publication = Publication {
            id: "m".to_owned(),
            readable_until: accipiter_ports::UtcTimestamp::from_unix_nanoseconds(0),
            tables: vec![
                table("gold.sales.orders", &location),
                table("silver.sales.orders", &other.to_string_lossy()),
                table("bronze.sales.orders", "/absent/file.duckdb"),
            ],
        };
        assert_eq!(check_source(&publication, "gold"), Ok(()));
        for name in ["silver", "bronze", "platinum"] {
            assert_eq!(
                check_source(&publication, name),
                Err(ExecutionError::SourceUnavailable),
                "{name}"
            );
        }
        let before = std::fs::read(&database).unwrap();
        assert_eq!(before, b"01234567DUCK");
        let _ = std::fs::remove_dir_all(&directory);
    }

    #[test]
    fn exd_4_1_a_data_source_is_checked_by_the_parts_of_a_quoted_name() {
        let absent = "/absent/file.duckdb";
        let database =
            std::env::temp_dir().join(format!("accipiter-check-quoted-{}", std::process::id()));
        std::fs::write(&database, b"01234567DUCK").unwrap();
        let location = database.to_string_lossy();
        let publication = Publication {
            id: "m".to_owned(),
            readable_until: accipiter_ports::UtcTimestamp::from_unix_nanoseconds(0),
            tables: vec![
                table(r#""go.ld"."sales"."orders""#, &location),
                table(r#""silver"."sales"."orders""#, absent),
            ],
        };
        assert_eq!(check_source(&publication, "go.ld"), Ok(()));
        // The table of the default database is of every source, and this one cannot be read.
        let mut with_default = publication;
        with_default.tables.push(table(r#""main"."a.b""#, absent));
        assert_eq!(
            check_source(&with_default, "go.ld"),
            Err(ExecutionError::SourceUnavailable)
        );
        let _ = std::fs::remove_file(&database);
    }

    #[test]
    fn exd_4_2_every_source_is_attached_read_only_under_its_name() {
        let database = AttachedDatabase {
            name: "conformance:sample".to_owned(),
            location: "/data/it's.duckdb".to_owned(),
            required: true,
            encryption_key: None,
        };
        assert_eq!(
            file_statement(&database),
            "ATTACH '/data/it''s.duckdb' AS \"conformance:sample\" (READ_ONLY)"
        );
    }

    /// The statement that attaches the catalog `location` at the snapshot 42.
    fn pinned_statement(location: &str, data_path: Option<&str>) -> String {
        let catalog = AttachedCatalog {
            location: location.to_owned(),
            pinned: crate::publication::PinnedSnapshot {
                snapshot_id: 42,
                data_path: data_path.map(str::to_owned),
            },
            relations: Vec::new(),
        };
        catalog_statement(&catalog, "accipiter.catalog.0")
    }

    #[test]
    fn exd_4_4_a_ducklake_catalog_is_attached_read_only_at_its_snapshot() {
        assert_eq!(
            pinned_statement("ducklake:/lake/gold.ducklake", Some("/lake/files/")),
            "ATTACH 'ducklake:/lake/gold.ducklake' AS \"accipiter.catalog.0\" \
             (READ_ONLY, SNAPSHOT_VERSION 42, DATA_PATH '/lake/files/')"
        );
    }

    #[test]
    fn exd_4_5_without_a_data_path_the_catalog_metadata_applies() {
        assert_eq!(
            pinned_statement("ducklake:/lake/gold.ducklake", None),
            "ATTACH 'ducklake:/lake/gold.ducklake' AS \"accipiter.catalog.0\" (READ_ONLY, SNAPSHOT_VERSION 42)"
        );
    }

    #[test]
    fn exd_4_5_a_quote_in_a_location_or_a_data_path_stays_a_literal() {
        assert_eq!(
            pinned_statement(
                "ducklake:/lake/it's', SNAPSHOT_VERSION 1); --.ducklake",
                Some("/lake/o'files/")
            ),
            "ATTACH 'ducklake:/lake/it''s'', SNAPSHOT_VERSION 1); --.ducklake' AS \"accipiter.catalog.0\" \
             (READ_ONLY, SNAPSHOT_VERSION 42, DATA_PATH '/lake/o''files/')"
        );
    }

    #[test]
    fn exd_4_10_a_sqlite_metadata_file_must_be_a_sqlite_database() {
        let directory =
            std::env::temp_dir().join(format!("accipiter-sqlite-header-{}", std::process::id()));
        std::fs::create_dir_all(&directory).unwrap();
        let sqlite = directory.join("gold.sqlite");
        std::fs::write(&sqlite, b"SQLite format 3\0rest of the page").unwrap();
        let duckdb = directory.join("gold.ducklake");
        std::fs::write(&duckdb, b"01234567DUCKrest of the header").unwrap();
        let sqlite = sqlite.to_string_lossy().into_owned();
        let duckdb = duckdb.to_string_lossy().into_owned();
        assert_eq!(check_engine(&sqlite, MetadataFormat::Sqlite), Ok(()));
        assert_eq!(check_engine(&duckdb, MetadataFormat::DuckDb), Ok(()));
        assert_eq!(
            check_engine(&duckdb, MetadataFormat::Sqlite),
            Err(QueryFailure::SourceEngineMismatch)
        );
        assert_eq!(
            check_engine(&sqlite, MetadataFormat::DuckDb),
            Err(QueryFailure::SourceEngineMismatch)
        );
        let _ = std::fs::remove_dir_all(&directory);
    }

    #[test]
    fn exd_4_5_a_sqlite_catalog_is_attached_read_only_at_its_snapshot() {
        assert_eq!(
            pinned_statement("ducklake:sqlite:/lake/it's.sqlite", Some("/lake/files/")),
            "ATTACH 'ducklake:sqlite:/lake/it''s.sqlite' AS \"accipiter.catalog.0\" \
             (READ_ONLY, SNAPSHOT_VERSION 42, DATA_PATH '/lake/files/')"
        );
    }

    #[test]
    fn exd_4_13_the_key_of_an_encrypted_source_is_handed_to_the_engine() {
        let database = AttachedDatabase {
            name: "gold".to_owned(),
            location: "/data/gold.duckdb".to_owned(),
            required: true,
            encryption_key: Some(SecretText::new("k'1".to_owned())),
        };
        assert_eq!(
            file_statement(&database),
            "ATTACH '/data/gold.duckdb' AS \"gold\" (READ_ONLY, ENCRYPTION_KEY 'k''1')"
        );
        assert!(!format!("{database:?}").contains("k'1"));
    }
    /// A database file `gold.duckdb` in `sources` with one table of one row.
    fn gold_file(sources: &std::path::Path) -> std::path::PathBuf {
        let file = sources.join("gold.duckdb");
        let writer = Connection::open(&file).unwrap();
        writer
            .execute_batch("CREATE TABLE orders (n INTEGER); INSERT INTO orders VALUES (1);")
            .unwrap();
        file
    }

    #[test]
    fn exd_3_2a_a_write_inside_the_allowed_directories_fails_on_a_read_only_source() {
        use std::num::NonZeroU32;

        use crate::engine::{EXPECTED_ENGINE_VERSION, Engine};
        use crate::preparation::{LaneResources, Preparation};

        let root = std::env::temp_dir().join(format!("accipiter-read-only-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let sources = root.join("sources");
        let temporary = root.join("temporary");
        let extensions = root.join("extensions");
        for directory in [&sources, &temporary, &extensions] {
            std::fs::create_dir_all(directory).unwrap();
        }
        let file = gold_file(&sources);
        let before = std::fs::read(&file).unwrap();
        let preparation = Preparation::new(
            LaneResources::new(256 << 20, NonZeroU32::MIN, 64 << 20),
            temporary,
            extensions,
            vec![sources.to_string_lossy().into_owned()],
        );
        let engine = Engine::open(&preparation, EXPECTED_ENGINE_VERSION).unwrap();
        let connection = engine.connection();
        let database = AttachedDatabase {
            name: "gold".to_owned(),
            location: file.to_string_lossy().into_owned(),
            required: true,
            encryption_key: None,
        };
        connection
            .execute_batch(&file_statement(&database))
            .unwrap();
        let count: i64 = connection
            .query_row("SELECT count(*) FROM gold.orders", [], |row| row.get(0))
            .unwrap();
        assert_eq!(count, 1, "the source is inside the allowed directories");
        for write in [
            "INSERT INTO gold.orders VALUES (2)",
            "UPDATE gold.orders SET n = 3",
            "DELETE FROM gold.orders",
            "CREATE TABLE gold.other (n INTEGER)",
            "DROP TABLE gold.orders",
        ] {
            assert!(connection.execute_batch(write).is_err(), "{write}");
        }
        drop(engine);
        assert_eq!(std::fs::read(&file).unwrap(), before);
        let _ = std::fs::remove_dir_all(&root);
    }
}
