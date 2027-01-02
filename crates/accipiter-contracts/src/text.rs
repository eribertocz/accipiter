//! Constrained strings of the schemas, as newtypes (ENG-3.8).
//!
//! Each type accepts exactly the strings its schema accepts (`minLength`, `pattern`, `format`).
//! Types that carry a session ticket, a signature or a signed receipt never show their content
//! in `Debug` (ENG-3.10, IDN-1.7).

use std::fmt;

use serde::{Deserialize, Serialize};

use crate::timestamp;

/// A value that does not meet the constraint of its schema.
///
/// It names the constraint and never the value, which may be secret (ENG-3.10).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ValueError {
    constraint: &'static str,
}

impl ValueError {
    /// An error for a value that is not `constraint`.
    #[must_use]
    pub const fn new(constraint: &'static str) -> Self {
        Self { constraint }
    }

    /// The constraint the value does not meet.
    #[must_use]
    pub const fn constraint(&self) -> &'static str {
        self.constraint
    }
}

impl fmt::Display for ValueError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "expected {}", self.constraint)
    }
}

impl std::error::Error for ValueError {}

/// Declares a string newtype that accepts only the strings `$accepts` approves.
macro_rules! constrained_string {
    ($(#[$doc:meta])* $name:ident, $accepts:path, $constraint:literal) => {
        $(#[$doc])*
        #[derive(Clone, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
        #[serde(try_from = "String", into = "String")]
        pub struct $name(String);

        impl $name {
            /// The text of the value.
            #[must_use]
            pub fn as_str(&self) -> &str {
                &self.0
            }
        }

        impl TryFrom<String> for $name {
            type Error = ValueError;

            fn try_from(text: String) -> Result<Self, ValueError> {
                if $accepts(&text) {
                    Ok(Self(text))
                } else {
                    Err(ValueError::new($constraint))
                }
            }
        }

        impl From<$name> for String {
            fn from(value: $name) -> Self {
                value.0
            }
        }
    };
}

/// Shows the text of a value in `Debug`.
macro_rules! debug_shows_text {
    ($name:ident) => {
        impl fmt::Debug for $name {
            fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
                formatter
                    .debug_tuple(stringify!($name))
                    .field(&self.0)
                    .finish()
            }
        }
    };
}

/// Hides the text of a secret value in `Debug` (ENG-3.10).
macro_rules! debug_hides_text {
    ($name:ident) => {
        impl fmt::Debug for $name {
            fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
                formatter.write_str(concat!(stringify!($name), "(<hidden>)"))
            }
        }
    };
}

fn is_non_empty(text: &str) -> bool {
    !text.is_empty()
}

fn is_uuid(text: &str) -> bool {
    text.len() == 36
        && text.char_indices().all(|(index, character)| match index {
            8 | 13 | 18 | 23 => character == '-',
            _ => character.is_ascii_hexdigit(),
        })
}

fn is_sha256_reference(text: &str) -> bool {
    text.starts_with("sha256:")
}

/// The prefixes of the algorithms of a result fingerprint: the one this version computes, and that
/// of the receipts that earlier versions kept (RCP-3.4a).
const FINGERPRINT_PREFIXES: [&str; 2] = ["acc-fp2:", "acc-fp1:"];

fn is_result_fingerprint(text: &str) -> bool {
    FINGERPRINT_PREFIXES
        .iter()
        .any(|prefix| text.starts_with(prefix))
}

fn is_catalog_version(text: &str) -> bool {
    text.strip_prefix("acc-cat1:").is_some_and(|digits| {
        digits.len() == 64
            && digits
                .bytes()
                .all(|byte| matches!(byte, b'0'..=b'9' | b'a'..=b'f'))
    })
}

fn is_idempotency_key(text: &str) -> bool {
    (1..=128).contains(&text.len()) && text.bytes().all(|byte| (0x20..=0x7E).contains(&byte))
}

constrained_string!(
    /// A string with `minLength: 1`.
    NonEmptyText,
    is_non_empty,
    "a non-empty string"
);
debug_shows_text!(NonEmptyText);

impl NonEmptyText {
    /// A fixed text of this crate, such as the text or the message of a code. The tests of
    /// [`crate::codes`] check that every such text is non-empty.
    pub(crate) fn fixed(text: &'static str) -> Self {
        Self(text.to_owned())
    }
}

constrained_string!(
    /// A string with `format: uuid`: 32 hexadecimal digits in the groups 8-4-4-4-12.
    Uuid,
    is_uuid,
    "a UUID"
);
debug_shows_text!(Uuid);

impl From<crate::RequestId> for Uuid {
    /// The `request_id` field of a document: the lower-case hyphenated form of the identifier.
    fn from(request_id: crate::RequestId) -> Self {
        Self(request_id.to_string())
    }
}

constrained_string!(
    /// A string with `format: date-time`: an RFC 3339 date-time with its offset.
    Timestamp,
    timestamp::is_date_time,
    "an RFC 3339 date-time"
);
debug_shows_text!(Timestamp);

constrained_string!(
    /// A string with the pattern `^sha256:`.
    Sha256Reference,
    is_sha256_reference,
    "a string that starts with sha256:"
);
debug_shows_text!(Sha256Reference);

constrained_string!(
    /// A result fingerprint: a string that starts with the name of its algorithm, `acc-fp2:`, or
    /// `acc-fp1:` in a receipt of a version before 0.11.0 (RCP-3.4a).
    ResultFingerprint,
    is_result_fingerprint,
    "a string that starts with acc-fp2: or acc-fp1:"
);
debug_shows_text!(ResultFingerprint);

constrained_string!(
    /// A version of a catalog (DIS-2.2a): the pattern `^acc-cat1:[0-9a-f]{64}$`.
    CatalogVersion,
    is_catalog_version,
    "acc-cat1: and 64 lower-case hexadecimal digits"
);
debug_shows_text!(CatalogVersion);

constrained_string!(
    /// An idempotency key: 1 to 128 printable ASCII characters (`^[\x20-\x7E]{1,128}$`).
    IdempotencyKey,
    is_idempotency_key,
    "1 to 128 printable ASCII characters"
);
debug_shows_text!(IdempotencyKey);

constrained_string!(
    /// A session ticket (`minLength: 1`). `Debug` hides it (IDN-1.7).
    SessionTicket,
    is_non_empty,
    "a non-empty string"
);
debug_hides_text!(SessionTicket);

impl SessionTicket {
    /// What stands for a value that was presented as a ticket and is not one, not even as text:
    /// it is refused like any other malformed ticket, and never read as no ticket (API-2.3a).
    #[must_use]
    pub fn unreadable() -> Self {
        Self(".".to_owned())
    }
}

constrained_string!(
    /// A signed receipt, as a JWS (`minLength: 1`). `Debug` hides it.
    SignedReceipt,
    is_non_empty,
    "a non-empty string"
);
debug_hides_text!(SignedReceipt);

constrained_string!(
    /// A signed session summary, as a JWS (`minLength: 1`) of `contracts/session-summary.md`
    /// (RCP-6.8a). `Debug` hides it.
    SignedSessionSummary,
    is_non_empty,
    "a non-empty string"
);
debug_hides_text!(SignedSessionSummary);

constrained_string!(
    /// A signature (`minLength: 1`). `Debug` hides it.
    Signature,
    is_non_empty,
    "a non-empty string"
);
debug_hides_text!(Signature);

constrained_string!(
    /// A time-stamp token of a time-stamping authority (`minLength: 1`). `Debug` hides it.
    TimeStampToken,
    is_non_empty,
    "a non-empty string"
);
debug_hides_text!(TimeStampToken);
