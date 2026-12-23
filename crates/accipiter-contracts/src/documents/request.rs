//! `accipiter.request`: the request every door hands to the core (`spec/contracts/request.md`).

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

use crate::common::ResultFormat;
use crate::presence::present;
use crate::read::Contract;
use crate::text::{IdempotencyKey, NonEmptyText, SessionTicket, Timestamp, ValueError};
use crate::version::{ContractVersion, contract_name};

contract_name!(RequestContract, "accipiter.request");

/// An `accipiter.request` document. The schema allows no additional properties.
///
/// Optional fields keep their absence: the defaults of the schema (`result_format` is `arrow`,
/// `allow_background` is `false`) are not filled in when reading.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(try_from = "RequestFields", into = "RequestFields")]
pub struct Request {
    /// `contract`.
    pub contract: RequestContract,
    /// `contract_version`.
    pub contract_version: ContractVersion<1>,
    /// Exactly one of `query` and `sql` (`oneOf`).
    pub form: RequestForm,
    /// `time_zone`: an IANA name.
    pub time_zone: Option<NonEmptyText>,
    /// `reference_time`.
    pub reference_time: Option<Timestamp>,
    /// `session`: a session ticket.
    pub session: Option<SessionTicket>,
    /// `result_format`.
    pub result_format: Option<ResultFormat>,
    /// `idempotency_key`.
    pub idempotency_key: Option<IdempotencyKey>,
    /// `allow_background`.
    pub allow_background: Option<bool>,
}

/// The form of the question: the `query` or the `sql` field.
#[derive(Debug, Clone, PartialEq)]
pub enum RequestForm {
    /// `query`: the wide-table form of Menura, an object.
    Query(Map<String, Value>),
    /// `sql`: the SQL form of Menura.
    Sql(NonEmptyText),
}

impl Request {
    /// The request Accipiter itself writes to ask `form`, with no other member.
    #[must_use]
    pub fn asking(form: RequestForm) -> Self {
        Self {
            contract: RequestContract,
            contract_version: ContractVersion::fixed(<Self as Contract>::VERSION),
            form,
            time_zone: None,
            reference_time: None,
            session: None,
            result_format: None,
            idempotency_key: None,
            allow_background: None,
        }
    }
}

impl Contract for Request {
    const NAME: &'static str = RequestContract::TEXT;
    const VERSION: &'static str = "1.0.0";
    const MAJOR_VERSION: u64 = 1;
}

/// The fields as they are written, before `oneOf` is checked.
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct RequestFields {
    contract: RequestContract,
    contract_version: ContractVersion<1>,
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    query: Option<Map<String, Value>>,
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    sql: Option<NonEmptyText>,
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    time_zone: Option<NonEmptyText>,
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    reference_time: Option<Timestamp>,
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    session: Option<SessionTicket>,
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    result_format: Option<ResultFormat>,
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    idempotency_key: Option<IdempotencyKey>,
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    allow_background: Option<bool>,
}

impl TryFrom<RequestFields> for Request {
    type Error = ValueError;

    fn try_from(fields: RequestFields) -> Result<Self, ValueError> {
        let form = match (fields.query, fields.sql) {
            (Some(query), None) => RequestForm::Query(query),
            (None, Some(sql)) => RequestForm::Sql(sql),
            _ => return Err(ValueError::new("exactly one of query and sql")),
        };
        Ok(Self {
            contract: fields.contract,
            contract_version: fields.contract_version,
            form,
            time_zone: fields.time_zone,
            reference_time: fields.reference_time,
            session: fields.session,
            result_format: fields.result_format,
            idempotency_key: fields.idempotency_key,
            allow_background: fields.allow_background,
        })
    }
}

impl From<Request> for RequestFields {
    fn from(request: Request) -> Self {
        let (query, sql) = match request.form {
            RequestForm::Query(query) => (Some(query), None),
            RequestForm::Sql(sql) => (None, Some(sql)),
        };
        Self {
            contract: request.contract,
            contract_version: request.contract_version,
            query,
            sql,
            time_zone: request.time_zone,
            reference_time: request.reference_time,
            session: request.session,
            result_format: request.result_format,
            idempotency_key: request.idempotency_key,
            allow_background: request.allow_background,
        }
    }
}
