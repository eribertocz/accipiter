//! `accipiter.result`: a result in the `json` format (`spec/contracts/result.md`).

use std::fmt;

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

use crate::read::Contract;
use crate::text::{NonEmptyText, SignedReceipt, Uuid};
use crate::version::{ContractVersion, contract_name};

contract_name!(ResultContract, "accipiter.result");

/// An `accipiter.result` document. The schema allows additional properties: they are kept in
/// [`QueryResult::additional`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct QueryResult {
    /// `contract`.
    pub contract: ResultContract,
    /// `contract_version`.
    pub contract_version: ContractVersion<1>,
    /// `request_id`.
    pub request_id: Uuid,
    /// `columns`.
    pub columns: Vec<ResultColumn>,
    /// `rows`: the values, one array per row. `Debug` shows only how many rows there are.
    pub rows: ResultRows,
    /// `receipt`: the signed receipt, a JWS. `Debug` hides it.
    pub receipt: SignedReceipt,
    /// `may_have_more`: whether the field may have more values than the rows. Only "values of a
    /// field" answers it (DIS-5.3a).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub may_have_more: Option<bool>,
    /// Properties the schema does not name.
    #[serde(flatten)]
    pub additional: Map<String, Value>,
}

/// One column of a result.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ResultColumn {
    /// `name`.
    pub name: NonEmptyText,
    /// `type`: the logical type.
    #[serde(rename = "type")]
    pub logical_type: NonEmptyText,
    /// Properties the schema does not name.
    #[serde(flatten)]
    pub additional: Map<String, Value>,
}

/// The rows of a result. `Debug` never shows a value (ENG-3.10).
#[derive(Clone, PartialEq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct ResultRows(pub Vec<Vec<Value>>);

impl fmt::Debug for ResultRows {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "ResultRows({} rows)", self.0.len())
    }
}

impl Contract for QueryResult {
    const NAME: &'static str = ResultContract::TEXT;
    const VERSION: &'static str = "1.1.0";
    const MAJOR_VERSION: u64 = 1;
}
