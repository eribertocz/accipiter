//! Attaching the databases of a publication to the engine of a worker process, read-only and
//! under the names of EXD-4.1, and detaching them to read another (EXD-4.2, EXD-4.8 to
//! EXD-4.10, EXD-4.13).
//!
//! Only the location, the name and the key of a source enter these statements, as literals and
//! a quoted identifier; no value of a request does (EXD-5.1). The key is handed to the engine
//! inside the statement, in memory, and never written anywhere else (EXD-4.3).

use std::collections::BTreeSet;
use std::fs::File;
use std::io::Read;

use duckdb::Connection;

use crate::engine::literal;
use crate::failure::ExecutionError;
use crate::messages::QueryFailure;
use crate::publication::{AttachedDatabase, PinKind, Publication, PublicationSources};

/// Where a `DuckDB` database file has its magic bytes.
const MAGIC_OFFSET: usize = 8;
/// The magic bytes of a `DuckDB` database file.
const MAGIC: &[u8; 4] = b"DUCK";
/// The name of the in-memory working database (EXD-3.6).
const WORKING_DATABASE: &str = "memory";

/// Attaches every database of `sources` read-only, and makes the default one, if any, the
/// default database of the connection (EXD-4.1). A database no needed table is read from is
/// left out when it cannot be attached (decision 0081); on any other failure nothing stays
/// attached.
///
/// # Errors
///
/// [`QueryFailure::SourceEngineMismatch`] when a file is not a `DuckDB` database (EXD-4.10), and
/// [`QueryFailure::SourceUnavailable`] when a file cannot be read or attached (EXD-6.7,
/// EXD-4.13).
pub fn attach_all(
    connection: &Connection,
    sources: &PublicationSources,
) -> Result<(), QueryFailure> {
    let mut attached = Vec::new();
    for database in &sources.databases {
        let outcome = check_engine(&database.location).and_then(|()| {
            connection
                .execute_batch(&attach_statement(database))
                .map_err(|_| QueryFailure::SourceUnavailable)
        });
        match outcome {
            Ok(()) => attached.push(database.clone()),
            Err(_) if !database.required => {}
            Err(failure) => {
                let _ = detach(connection, &attached);
                return Err(failure);
            }
        }
    }
    let default = attached.iter().find(|database| database.default);
    if let Some(default) = default
        && connection
            .execute_batch(&format!("USE {}", identifier(&default.name)))
            .is_err()
    {
        let _ = detach(connection, &attached);
        return Err(QueryFailure::SourceUnavailable);
    }
    Ok(())
}

/// Detaches every database of `sources`, once the working database is the default again
/// (EXD-4.8).
///
/// # Errors
///
/// [`QueryFailure::SourceUnavailable`] when one cannot be detached.
pub fn detach_all(
    connection: &Connection,
    sources: &PublicationSources,
) -> Result<(), QueryFailure> {
    detach(connection, &sources.databases)
}

fn detach(connection: &Connection, databases: &[AttachedDatabase]) -> Result<(), QueryFailure> {
    connection
        .execute_batch(&format!("USE {WORKING_DATABASE}"))
        .map_err(|_| QueryFailure::SourceUnavailable)?;
    for database in databases {
        connection
            .execute_batch(&format!(
                "DETACH DATABASE IF EXISTS {}",
                identifier(&database.name)
            ))
            .map_err(|_| QueryFailure::SourceUnavailable)?;
    }
    Ok(())
}

/// Checks, reading only, that the data source `name` can be read in `publication`: it has at
/// least one `live` `duckdb` table, and the file of each is a `DuckDB` database that can be read
/// (EXD-4.1, EXD-4.9, EXD-4.10). A two-part table belongs to every source, since it is read from
/// the database the plan's `data_source` names (EXD-4.11). The check of `accipiter check
/// --connect` (ADM-2.4a): nothing is attached and nothing is written.
///
/// # Errors
///
/// [`ExecutionError::SourceUnavailable`] when the source has no such table or a file cannot be
/// read as a `DuckDB` database.
pub fn check_source(publication: &Publication, name: &str) -> Result<(), ExecutionError> {
    let locations: BTreeSet<&str> = publication
        .tables
        .iter()
        .filter(|table| table.pin == PinKind::Live && table.engine == "duckdb")
        .filter(
            |table| match table.physical.split('.').collect::<Vec<_>>().as_slice() {
                [catalog, _, _] => *catalog == name,
                [_, _] => true,
                _ => false,
            },
        )
        .map(|table| table.location.as_str())
        .collect();
    if locations.is_empty() {
        return Err(ExecutionError::SourceUnavailable);
    }
    locations
        .into_iter()
        .try_for_each(check_engine)
        .map_err(|_| ExecutionError::SourceUnavailable)
}

/// Checks that the file at `location` is a `DuckDB` database before it is read (EXD-4.10).
fn check_engine(location: &str) -> Result<(), QueryFailure> {
    let mut header = [0_u8; MAGIC_OFFSET + MAGIC.len()];
    File::open(location)
        .and_then(|mut file| file.read_exact(&mut header))
        .map_err(|_| QueryFailure::SourceUnavailable)?;
    if &header[MAGIC_OFFSET..] == MAGIC {
        Ok(())
    } else {
        Err(QueryFailure::SourceEngineMismatch)
    }
}

/// `ATTACH '<location>' AS "<name>" (READ_ONLY[, ENCRYPTION_KEY '<key>'])` (EXD-4.2, EXD-4.13).
fn attach_statement(database: &AttachedDatabase) -> String {
    let key = database
        .encryption_key
        .as_ref()
        .map_or_else(String::new, |key| {
            format!(", ENCRYPTION_KEY {}", literal(key.expose()))
        });
    format!(
        "ATTACH {} AS {} (READ_ONLY{key})",
        literal(&database.location),
        identifier(&database.name)
    )
}

/// `name` as a quoted identifier: between double quotes, each double quote doubled.
fn identifier(name: &str) -> String {
    format!("\"{}\"", name.replace('"', "\"\""))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::secret::SecretText;

    fn table(physical: &str, location: &str) -> crate::publication::PublishedTable {
        crate::publication::PublishedTable {
            physical: physical.to_owned(),
            engine: "duckdb".to_owned(),
            location: location.to_owned(),
            encrypted: false,
            pin: PinKind::Live,
        }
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
    fn exd_4_2_every_source_is_attached_read_only_under_its_name() {
        let database = AttachedDatabase {
            name: "conformance:sample".to_owned(),
            location: "/data/it's.duckdb".to_owned(),
            default: true,
            required: true,
            encryption_key: None,
        };
        assert_eq!(
            attach_statement(&database),
            "ATTACH '/data/it''s.duckdb' AS \"conformance:sample\" (READ_ONLY)"
        );
    }

    #[test]
    fn exd_4_13_the_key_of_an_encrypted_source_is_handed_to_the_engine() {
        let database = AttachedDatabase {
            name: "gold".to_owned(),
            location: "/data/gold.duckdb".to_owned(),
            default: false,
            required: true,
            encryption_key: Some(SecretText::new("k'1".to_owned())),
        };
        assert_eq!(
            attach_statement(&database),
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
            default: false,
            required: true,
            encryption_key: None,
        };
        connection
            .execute_batch(&attach_statement(&database))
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
