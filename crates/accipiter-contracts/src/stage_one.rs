//! Stage 1 of the request path: the check of the request document (REC-2.1 to REC-2.3, REC-2.5).
//!
//! [`check_request`] takes the raw bytes of a request and returns its [`Request`], or the
//! [`Rejection`] of the first check of REC-2.3 that fails, in this order: size, a JSON object in
//! UTF-8, `contract` then `contract_version`, unknown fields, the type and form of each known
//! field, and exactly one of `query` and `sql`.

use serde::de::DeserializeOwned;
use serde_json::{Map, Value};

use crate::codes::ErrorCode;
use crate::common::ResultFormat;
use crate::documents::request::{Request, RequestContract, RequestForm};
use crate::failure::AccipiterError;
use crate::request_id::RequestId;
use crate::text::{IdempotencyKey, NonEmptyText, SessionTicket, Timestamp};
use crate::version::ContractVersion;

/// The only `contract_version` of `accipiter.request` that 0.3.0 publishes (REC-2.3 step 3).
const ACCEPTED_CONTRACT_VERSION: &str = "1.0.0";

/// The fields of `accipiter.request`, in the order of `spec/contracts/request.md`.
const KNOWN_FIELDS: [&str; 10] = [
    "contract",
    "contract_version",
    "query",
    "sql",
    "time_zone",
    "reference_time",
    "session",
    "result_format",
    "idempotency_key",
    "allow_background",
];

/// The maximum size of a request, in bytes (REC-2.5).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RequestSizeLimit(usize);

impl RequestSizeLimit {
    /// 1 MiB **[Default]** (REC-2.5).
    pub const DEFAULT: Self = Self(1024 * 1024);

    /// A limit of `bytes` bytes.
    #[must_use]
    pub const fn new(bytes: usize) -> Self {
        Self(bytes)
    }

    /// The limit, in bytes.
    #[must_use]
    pub const fn bytes(self) -> usize {
        self.0
    }
}

impl Default for RequestSizeLimit {
    fn default() -> Self {
        Self::DEFAULT
    }
}

/// The first check of REC-2.3 that a request fails.
///
/// No variant carries any value of the request (ENG-3.10); `location` names a member only.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Rejection {
    /// The request is over the size limit (REC-2.5): `ACC_REC_REQUEST_TOO_LARGE`, no `location`.
    TooLarge,
    /// `ACC_REC_REQUEST_MALFORMED` (REC-2.3 steps 2 to 5).
    Malformed {
        /// The JSON Pointer of the failing member, `""` for the whole request (ERR-2.2).
        location: String,
    },
    /// Not exactly one of `query` and `sql` (REC-2.2): `ACC_REC_QUERY_OR_SQL`.
    QueryOrSql {
        /// The JSON Pointer of the request, `""` when it is the whole body (ERR-2.2).
        location: String,
    },
}

impl Rejection {
    /// The code of the rejection.
    #[must_use]
    pub const fn code(&self) -> ErrorCode {
        match self {
            Self::TooLarge => ErrorCode::RecRequestTooLarge,
            Self::Malformed { .. } => ErrorCode::RecRequestMalformed,
            Self::QueryOrSql { .. } => ErrorCode::RecQueryOrSql,
        }
    }

    /// The `location` of the rejection, a JSON Pointer into the request (ERR-2.2); `None` for
    /// size.
    #[must_use]
    pub fn location(&self) -> Option<String> {
        match self {
            Self::TooLarge => None,
            Self::Malformed { location } | Self::QueryOrSql { location } => Some(location.clone()),
        }
    }

    /// The same rejection of a request that is the member at `place`, a JSON Pointer, of a body:
    /// its `location` counts from the body.
    #[must_use]
    pub fn within(self, place: &str) -> Self {
        match self {
            Self::Malformed { location } => Self::Malformed {
                location: format!("{place}{location}"),
            },
            Self::QueryOrSql { location } => Self::QueryOrSql {
                location: format!("{place}{location}"),
            },
            Self::TooLarge => Self::TooLarge,
        }
    }

    /// The error of the rejection for the request `request_id`, with its `location`.
    #[must_use]
    pub fn error(&self, request_id: RequestId) -> AccipiterError {
        let error = AccipiterError::new(self.code(), request_id);
        match self.location() {
            Some(location) => error.with_location(location),
            None => error,
        }
    }
}

/// Checks the raw bytes of a request in the order of REC-2.3 and returns its document.
///
/// The size is checked against `limit` before any parsing (REC-2.5). Optional fields keep their
/// absence: no default is filled in.
///
/// # Errors
///
/// The [`Rejection`] of the first check that fails.
pub fn check_request(bytes: &[u8], limit: RequestSizeLimit) -> Result<Request, Rejection> {
    if bytes.len() > limit.bytes() {
        return Err(Rejection::TooLarge);
    }
    check_request_members(&json_object(bytes)?)
}

/// As [`check_request`], of a request that is a member of a body already read: from step 3 of
/// REC-2.3, with its locations counted from the request.
///
/// # Errors
///
/// The [`Rejection`] of the first check that fails.
pub fn check_request_members(members: &Map<String, Value>) -> Result<Request, Rejection> {
    check_contract(members)?;
    check_unknown_fields(members)?;
    let fields = KnownFields::read(members)?;
    let form = match (fields.query, fields.sql) {
        (Some(query), None) => RequestForm::Query(query),
        (None, Some(sql)) => RequestForm::Sql(sql),
        _ => {
            return Err(Rejection::QueryOrSql {
                location: String::new(),
            });
        }
    };
    Ok(Request {
        contract: RequestContract,
        contract_version: ContractVersion::fixed(ACCEPTED_CONTRACT_VERSION),
        form,
        time_zone: fields.time_zone,
        reference_time: fields.reference_time,
        session: fields.session,
        result_format: fields.result_format,
        idempotency_key: fields.idempotency_key,
        allow_background: fields.allow_background,
    })
}

/// The members of the request, which must be a JSON object in UTF-8 (REC-2.3 step 2).
fn json_object(bytes: &[u8]) -> Result<Map<String, Value>, Rejection> {
    object_members(bytes).ok_or_else(|| Rejection::Malformed {
        location: String::new(),
    })
}

/// The members of `bytes`, if they are a JSON object in UTF-8.
#[must_use]
pub fn object_members(bytes: &[u8]) -> Option<Map<String, Value>> {
    match serde_json::from_str(std::str::from_utf8(bytes).ok()?) {
        Ok(Value::Object(members)) => Some(members),
        _ => None,
    }
}

/// The first member of `members` that `known` does not name, in the lexicographic order of
/// member names.
#[must_use]
pub fn first_unknown<'a>(members: &'a Map<String, Value>, known: &[&str]) -> Option<&'a str> {
    members
        .keys()
        .map(String::as_str)
        .filter(|name| !known.contains(name))
        .min()
}

/// `contract`, then `contract_version` (REC-2.3 step 3).
fn check_contract(members: &Map<String, Value>) -> Result<(), Rejection> {
    let expected = [
        ("contract", RequestContract::TEXT),
        ("contract_version", ACCEPTED_CONTRACT_VERSION),
    ];
    for (name, value) in expected {
        if members.get(name).and_then(Value::as_str) != Some(value) {
            return Err(malformed(name));
        }
    }
    Ok(())
}

/// The first unknown member in the lexicographic order of member names (REC-2.3 step 4).
fn check_unknown_fields(members: &Map<String, Value>) -> Result<(), Rejection> {
    first_unknown(members, &KNOWN_FIELDS).map_or(Ok(()), |name| Err(malformed(name)))
}

/// The known fields after `contract` and `contract_version`, each of its type and form.
struct KnownFields {
    query: Option<Map<String, Value>>,
    sql: Option<NonEmptyText>,
    time_zone: Option<NonEmptyText>,
    reference_time: Option<Timestamp>,
    session: Option<SessionTicket>,
    result_format: Option<ResultFormat>,
    idempotency_key: Option<IdempotencyKey>,
    allow_background: Option<bool>,
}

impl KnownFields {
    /// Reads each field in the order of `spec/contracts/request.md` (REC-2.3 step 5).
    fn read(members: &Map<String, Value>) -> Result<Self, Rejection> {
        Ok(Self {
            query: field(members, "query")?,
            sql: field(members, "sql")?,
            time_zone: field(members, "time_zone")?,
            reference_time: field(members, "reference_time")?,
            session: field(members, "session")?,
            result_format: field(members, "result_format")?,
            idempotency_key: field(members, "idempotency_key")?,
            allow_background: field(members, "allow_background")?,
        })
    }
}

/// The member `name` as a `T`, `None` when absent, or the rejection on that member.
fn field<T: DeserializeOwned>(
    members: &Map<String, Value>,
    name: &str,
) -> Result<Option<T>, Rejection> {
    members
        .get(name)
        .map(|value| T::deserialize(value).map_err(|_| malformed(name)))
        .transpose()
}

/// `ACC_REC_REQUEST_MALFORMED` on the top-level member `name`.
fn malformed(name: &str) -> Rejection {
    Rejection::Malformed {
        location: pointer(name),
    }
}

/// The JSON Pointer of the top-level member `name` (RFC 6901).
#[must_use]
pub fn pointer(name: &str) -> String {
    format!("/{}", name.replace('~', "~0").replace('/', "~1"))
}
