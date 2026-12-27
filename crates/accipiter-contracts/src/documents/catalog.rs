//! `accipiter.catalog`: the catalog of a user (`spec/contracts/catalog.md`), and the elements it
//! holds, which the answers of [`crate::discover`] carry too.
//!
//! The members of `spec/contracts/catalog.md` have a field each. Any other property the schema
//! allows is kept, as it is, in the `additional` map of its element (CON-1.4).

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

use crate::presence::present;
use crate::read::Contract;
use crate::text::{CatalogVersion, NonEmptyText};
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
    pub catalog_version: CatalogVersion,
    /// `model`: the version of the model.
    pub model: NonEmptyText,
    /// `language`: the BCP 47 tag of the language used, `und` for the original text
    /// (DIS-10.2a).
    pub language: NonEmptyText,
    /// `datasets` of the page, possibly none.
    pub datasets: Vec<Dataset>,
    /// `metrics` of the page, possibly none.
    pub metrics: Vec<Metric>,
    /// `next_cursor`: absent in the last page (DIS-2.4a).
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

/// What a dataset, a field and a metric all have.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Described {
    /// `reference`, as Menura gives it (DIS-2.7).
    pub reference: NonEmptyText,
    /// `id`, if the model declares it (DIS-2.7).
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    pub id: Option<NonEmptyText>,
    /// `label`.
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    pub label: Option<String>,
    /// `description`.
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    pub description: Option<String>,
    /// `language`: only when a text of the element is not in the language of the document
    /// (DIS-10.2a).
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    pub language: Option<NonEmptyText>,
    /// `ai_context` (DIS-10.1a).
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    pub ai_context: Option<AiContext>,
    /// `business`: the object of Menura without change (DIS-10.1).
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    pub business: Option<Map<String, Value>>,
}

/// `ai_context`: what the model says to a language model, marked as not trusted. It never has
/// the `source` of Menura, which would tell the place of the element in the whole model
/// (DIS-10.1a).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AiContext {
    /// `value`, not interpreted.
    pub value: Value,
    /// `trust`.
    pub trust: NonEmptyText,
}

/// `type`: the logical type of Menura, without change.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LogicalType {
    /// `kind`.
    pub kind: NonEmptyText,
    /// Its other members, such as `precision`.
    #[serde(flatten)]
    pub additional: Map<String, Value>,
}

/// A dataset of the catalog.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Dataset {
    /// What every element has.
    #[serde(flatten)]
    pub described: Described,
    /// `fields`: absent in the list (DIS-2.4a).
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    pub fields: Option<Vec<DatasetField>>,
    /// Properties the schema does not name.
    #[serde(flatten)]
    pub additional: Map<String, Value>,
}

/// A field of a dataset.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DatasetField {
    /// What every element has.
    #[serde(flatten)]
    pub described: Described,
    /// `type`.
    #[serde(rename = "type")]
    pub logical_type: LogicalType,
    /// `personal`: whether it holds personal data (DIS-1.5a); absent in a document
    /// before 1.1.0, whose reader treats the field as personal.
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    pub personal: Option<bool>,
    /// `is_time`.
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    pub is_time: Option<bool>,
    /// `grains`: the time grains of a time field.
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    pub grains: Option<Vec<String>>,
    /// Properties the schema does not name.
    #[serde(flatten)]
    pub additional: Map<String, Value>,
}

/// A metric of the catalog.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Metric {
    /// What every element has.
    #[serde(flatten)]
    pub described: Described,
    /// `type`: absent in the list (DIS-2.4a).
    #[serde(
        rename = "type",
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    pub logical_type: Option<LogicalType>,
    /// `personal`: whether it holds personal data (DIS-1.5a); absent in the list
    /// (DIS-2.4a) and in a document before 1.1.0, whose reader treats the metric as personal.
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    pub personal: Option<bool>,
    /// `kind`.
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    pub kind: Option<MetricKind>,
    /// `reachable_datasets`: absent in the list (DIS-2.4a).
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    pub reachable_datasets: Option<Vec<NonEmptyText>>,
    /// Properties the schema does not name.
    #[serde(flatten)]
    pub additional: Map<String, Value>,
}

/// The kind of a metric, as Menura delivers it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MetricKind {
    /// `base`.
    Base,
    /// `derived`.
    Derived,
    /// `context`.
    Context,
}

impl Contract for Catalog {
    const NAME: &'static str = CatalogContract::TEXT;
    const VERSION: &'static str = "1.1.0";
    const MAJOR_VERSION: u64 = 1;
}

impl Catalog {
    /// The `contract_version` this version of Accipiter writes.
    #[must_use]
    pub fn written_version() -> ContractVersion<1> {
        ContractVersion::fixed(<Self as Contract>::VERSION)
    }
}
