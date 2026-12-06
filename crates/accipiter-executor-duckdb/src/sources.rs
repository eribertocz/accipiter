//! Attaching the databases of a publication to the engine of a worker process, read-only and
//! under the names of EXD-4.1, and detaching them to read another (EXD-4.2, EXD-4.8 to
//! EXD-4.10, EXD-4.13).
//!
//! Only the location, the name and the key of a source enter these statements, as literals and
//! a quoted identifier; no value of a request does (EXD-5.1). The key is handed to the engine
//! inside the statement, in memory, and never written anywhere else (EXD-4.3).

use std::fs::File;
use std::io::Read;

use duckdb::Connection;

use crate::engine::literal;
use crate::messages::QueryFailure;
use crate::publication::{AttachedDatabase, PublicationSources};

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
}
