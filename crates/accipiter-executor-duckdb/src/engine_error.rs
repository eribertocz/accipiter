//! The reason of an error of the engine, read from its message (EXD-4.7, EXD-6.4, EXD-6.5).
//!
//! Only the class of the engine's error and, for a runtime code of Menura, the prefix of the
//! raised message are read (Menura EXE-5.2, EXE-5.3); for a pinned `DuckLake` catalog, whether
//! the store answered that the pinned snapshot or one of its files does not exist (EXD-4.7).
//! The original message is kept only for the restricted technical log (EXD-6.6).

use std::path::Path;

use crate::failure::RuntimeCode;
use crate::messages::QueryFailure;
use crate::publication::AttachedDatabase;

/// How the engine starts the message of a value the SQL raised with `error(…)` (Menura
/// EXE-5.2).
const RAISED: &str = "Invalid Input Error: ";
/// How the engine starts the message of an exhausted memory cap or temporary disk.
const OUT_OF_MEMORY: &str = "Out of Memory Error";
/// How the engine starts the message of an interrupted query.
const INTERRUPTED: &str = "INTERRUPT Error";
/// How the engine starts the message of a `DuckLake` snapshot the catalog does not have.
const NO_SNAPSHOT: &str = "Invalid Input Error: No snapshot found at version ";
/// How the engine starts the message of a file it cannot open, before the quoted path.
const CANNOT_OPEN_FILE: &str = "IO Error: Cannot open file \"";

/// The reason of the engine error whose message is `message`. A `ResourcesExceeded` comes
/// back with `healthy` set; the engine checks it.
#[must_use]
pub fn classify_engine_error(message: &str) -> QueryFailure {
    if let Some(code) = message
        .strip_prefix(RAISED)
        .and_then(RuntimeCode::of_raised_message)
    {
        return QueryFailure::Runtime(code.text().to_owned());
    }
    if message.starts_with(OUT_OF_MEMORY) {
        return QueryFailure::ResourcesExceeded { healthy: true };
    }
    if message.starts_with(INTERRUPTED) {
        return QueryFailure::Interrupted;
    }
    QueryFailure::Engine(message.to_owned())
}

/// The reason of the engine error whose message is `message`, raised while attaching
/// `database`: the pinned snapshot of a `DuckLake` catalog does not exist (EXD-4.7), or the
/// source cannot be attached (EXD-6.7).
#[must_use]
pub fn classify_attach_error(database: &AttachedDatabase, message: &str) -> QueryFailure {
    if database.pinned.is_some() && message.starts_with(NO_SNAPSHOT) {
        QueryFailure::VersionExpired
    } else {
        QueryFailure::SourceUnavailable
    }
}

/// The reason of the engine error whose message is `message`, raised while reading with a
/// pinned `DuckLake` catalog attached, when the engine could not open a file: a file that does
/// not exist is a version that no longer exists (EXD-4.7); one that exists but cannot be opened
/// is a source that cannot be read (EXD-6.7). `None` for any other error.
#[must_use]
pub fn classify_pinned_read_error(message: &str) -> Option<QueryFailure> {
    let (path, _) = message.strip_prefix(CANNOT_OPEN_FILE)?.split_once('"')?;
    Some(if Path::new(path).exists() {
        QueryFailure::SourceUnavailable
    } else {
        QueryFailure::VersionExpired
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn exd_6_5_a_raised_runtime_code_is_that_menura_code() {
        assert_eq!(
            classify_engine_error("Invalid Input Error: RDER-01: the period is not complete"),
            QueryFailure::Runtime("RDER-01".to_owned())
        );
        assert_eq!(
            classify_engine_error("Invalid Input Error: RADD-04: x"),
            QueryFailure::Runtime("RADD-04".to_owned())
        );
    }

    #[test]
    fn exd_6_5_any_other_message_is_an_engine_error() {
        for message in [
            "Invalid Input Error: no code here",
            "Invalid Input Error: rder-01: lower case",
            "Invalid Input Error: RDER-1: one digit",
            "Conversion Error: Could not convert RDER-01: to INTEGER",
            "Catalog Error: Table with name x does not exist!",
            "Binder Error: RDER-01: not raised",
        ] {
            assert_eq!(
                classify_engine_error(message),
                QueryFailure::Engine(message.to_owned()),
                "{message}"
            );
        }
    }

    #[test]
    fn exd_6_4_an_exhausted_memory_is_resources_exceeded() {
        assert_eq!(
            classify_engine_error("Out of Memory Error: could not allocate block of size 256 KiB"),
            QueryFailure::ResourcesExceeded { healthy: true }
        );
    }

    fn database(pinned: bool) -> AttachedDatabase {
        AttachedDatabase {
            name: "gold".to_owned(),
            location: "ducklake:/lake/gold.ducklake".to_owned(),
            default: false,
            required: true,
            encryption_key: None,
            pinned: pinned.then_some(crate::publication::PinnedSnapshot {
                snapshot_id: 9,
                data_path: None,
            }),
        }
    }

    #[test]
    fn exd_4_7_a_snapshot_the_catalog_does_not_have_has_expired() {
        let message = "Invalid Input Error: No snapshot found at version 9";
        assert_eq!(
            classify_attach_error(&database(true), message),
            QueryFailure::VersionExpired
        );
        assert_eq!(
            classify_attach_error(&database(false), message),
            QueryFailure::SourceUnavailable
        );
        assert_eq!(
            classify_attach_error(&database(true), "IO Error: Cannot open database"),
            QueryFailure::SourceUnavailable
        );
    }

    #[test]
    fn exd_4_7_a_data_file_that_no_longer_exists_has_expired() {
        let existing = std::env::current_exe().unwrap();
        let message = |path: &Path| {
            format!(
                "IO Error: Cannot open file \"{}\": Permission denied",
                path.display()
            )
        };
        assert_eq!(
            classify_pinned_read_error(&message(Path::new("/absent/ducklake-1.parquet"))),
            Some(QueryFailure::VersionExpired)
        );
        assert_eq!(
            classify_pinned_read_error(&message(&existing)),
            Some(QueryFailure::SourceUnavailable)
        );
        assert_eq!(
            classify_pinned_read_error("Catalog Error: Table with name x does not exist!"),
            None
        );
    }

    #[test]
    fn exd_6_3_an_interrupted_query_is_reported_as_such() {
        assert_eq!(
            classify_engine_error("INTERRUPT Error: Interrupted!"),
            QueryFailure::Interrupted
        );
    }
}
