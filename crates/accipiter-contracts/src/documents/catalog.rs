//! `accipiter.catalog`: the catalog of a user (`spec/contracts/catalog.md`).
//!
//! The schema names few properties of datasets, fields and metrics; the others Menura declares
//! are kept, as they are, in the `additional` map of each element (DIS-1.5).

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

use crate::presence::present;
use crate::read::Contract;
use crate::text::NonEmptyText;
use crate::version::{ContractVersion, contract_name};

contract_name!(CatalogContract, "accipiter.catalog");

/// An `accipiter.catalog` document. The schema allows additional properties: they are kept in
/// [`Catalog::additional`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Catalog {
    /// `contract`.
    pub contract: CatalogContract,
    /// `contract_version`.
    pub contract_version: ContractVersion<1>,
    /// `catalog_version` (DIS-2.2).
    pub catalog_version: NonEmptyText,
    /// `model`.
    pub model: NonEmptyText,
    /// `language`: a BCP 47 tag (DIS-10.2).
    pub language: NonEmptyText,
    /// `datasets`.
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    pub datasets: Option<Vec<Dataset>>,
    /// `metrics`.
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    pub metrics: Option<Vec<Metric>>,
    /// `ambiguous_paths`, as Menura delivers them (DIS-3.3).
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    pub ambiguous_paths: Option<Vec<Value>>,
    /// `next_cursor` (DIS-2.4).
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    pub next_cursor: Option<NonEmptyText>,
    /// Properties the schema does not name.
    #[serde(flatten)]
    pub additional: Map<String, Value>,
}

/// A dataset of the catalog.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Dataset {
    /// `reference`.
    pub reference: NonEmptyText,
    /// `fields`.
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    pub fields: Option<Vec<DatasetField>>,
    /// Properties the schema does not name, such as `label` and `description`.
    #[serde(flatten)]
    pub additional: Map<String, Value>,
}

/// A field of a dataset.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DatasetField {
    /// `reference`.
    pub reference: NonEmptyText,
    /// `type`.
    #[serde(rename = "type")]
    pub field_type: NonEmptyText,
    /// Properties the schema does not name, such as `label` and `is_time`.
    #[serde(flatten)]
    pub additional: Map<String, Value>,
}

/// A metric of the catalog.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Metric {
    /// `reference`.
    pub reference: NonEmptyText,
    /// `reachable_datasets`.
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    pub reachable_datasets: Option<Vec<NonEmptyText>>,
    /// Properties the schema does not name, such as `description` and `class`.
    #[serde(flatten)]
    pub additional: Map<String, Value>,
}

impl Contract for Catalog {
    const NAME: &'static str = CatalogContract::TEXT;
    const VERSION: &'static str = "1.0.0";
    const MAJOR_VERSION: u64 = 1;
}
