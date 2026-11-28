//! `accipiter.session`: the description of a session (`spec/contracts/session.md`).

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

use crate::presence::{UniqueItems, present};
use crate::read::Contract;
use crate::text::{NonEmptyText, SessionTicket, Timestamp, Uuid};
use crate::version::{ContractVersion, contract_name};

contract_name!(SessionContract, "accipiter.session");

/// An `accipiter.session` document. The schema allows additional properties: they are kept in
/// [`Session::additional`]. `Debug` hides the ticket.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Session {
    /// `contract`.
    pub contract: SessionContract,
    /// `contract_version`.
    pub contract_version: ContractVersion<1>,
    /// `session_id`.
    pub session_id: Uuid,
    /// `kind` (SES-4.3).
    pub kind: SessionKind,
    /// `model`.
    pub model: NonEmptyText,
    /// `manifest_id`.
    pub manifest_id: NonEmptyText,
    /// `published_at`.
    pub published_at: Timestamp,
    /// `reference_time`.
    pub reference_time: Timestamp,
    /// `time_zone`.
    pub time_zone: NonEmptyText,
    /// `expires_at`.
    pub expires_at: Timestamp,
    /// `expiry_shortened` (SES-3.7).
    pub expiry_shortened: bool,
    /// `has_live_tables`.
    pub has_live_tables: bool,
    /// `ticket`: only when opening or renewing.
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    pub ticket: Option<SessionTicket>,
    /// `changed`: only when renewing (SES-5.3).
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    pub changed: Option<UniqueItems<SessionChange>>,
    /// Properties the schema does not name.
    #[serde(flatten)]
    pub additional: Map<String, Value>,
}

/// The kind of a session: `current` or `past`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SessionKind {
    /// `current`.
    Current,
    /// `past`.
    Past,
}

/// What changed when a session was renewed.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SessionChange {
    /// `data`.
    Data,
    /// `model`.
    Model,
}

impl Contract for Session {
    const NAME: &'static str = SessionContract::TEXT;
    const VERSION: &'static str = "1.0.0";
    const MAJOR_VERSION: u64 = 1;
}
