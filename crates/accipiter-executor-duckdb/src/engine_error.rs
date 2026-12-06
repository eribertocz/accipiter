//! The reason of an error of the engine, read from its message (EXD-6.4, EXD-6.5).
//!
//! Only the class of the engine's error and, for a runtime code of Menura, the prefix of the
//! raised message are read (Menura EXE-5.2, EXE-5.3). The original message is kept only for
//! the restricted technical log (EXD-6.6).

use crate::failure::RuntimeCode;
use crate::messages::QueryFailure;

/// How the engine starts the message of a value the SQL raised with `error(…)` (Menura
/// EXE-5.2).
const RAISED: &str = "Invalid Input Error: ";
/// How the engine starts the message of an exhausted memory cap or temporary disk.
const OUT_OF_MEMORY: &str = "Out of Memory Error";
/// How the engine starts the message of an interrupted query.
const INTERRUPTED: &str = "INTERRUPT Error";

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

    #[test]
    fn exd_6_3_an_interrupted_query_is_reported_as_such() {
        assert_eq!(
            classify_engine_error("INTERRUPT Error: Interrupted!"),
            QueryFailure::Interrupted
        );
    }
}
