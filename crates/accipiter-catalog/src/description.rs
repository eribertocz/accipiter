//! The model description of Menura (contract 1.5.0), read once into the elements of
//! `accipiter.catalog` in their original language.
//!
//! Two of its members are read and dropped: `ai_context.source`, whose pointer tells the place
//! of the element in the whole model (DIS-10.1a), and `sql_metrics`, which no function delivers.
//! Any member this version does not know makes the description unreadable: what it says could
//! neither be delivered nor be left out in silence.

use accipiter_contracts::NonEmptyText;
use accipiter_contracts::discover::AmbiguousPath;
use accipiter_contracts::documents::catalog::{
    AiContext, Dataset, DatasetField, Described, LogicalType, Metric, MetricKind,
};
use accipiter_ports::PersonalMarks;
use serde::Deserialize;
use serde::de::IgnoredAny;
use serde_json::{Map, Value};

/// What a description says to one user.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Description {
    /// The version of the compiler that wrote it.
    pub(crate) compiler_version: String,
    /// The datasets with their fields, in the order of Menura.
    pub(crate) datasets: Vec<Dataset>,
    /// The metrics, in the order of Menura.
    pub(crate) metrics: Vec<Metric>,
    /// The ambiguous paths, in the order of Menura.
    pub(crate) ambiguous_paths: Vec<AmbiguousPath>,
}

impl Description {
    /// Reads `bytes`; `None` when they do not have the form of the contract.
    pub(crate) fn read(bytes: &[u8]) -> Option<Self> {
        let document: Document = serde_json::from_slice(bytes).ok()?;
        Some(Self {
            compiler_version: document.capabilities.compiler_version,
            datasets: document.datasets.into_iter().map(Dataset::from).collect(),
            metrics: document.metrics.into_iter().map(Metric::from).collect(),
            ambiguous_paths: document.ambiguous_paths,
        })
    }

    /// Marks each field and each metric as `marks` says (DIS-1.5a).
    pub(crate) fn mark(&mut self, marks: &dyn PersonalMarks) {
        for dataset in &mut self.datasets {
            for field in dataset.fields.iter_mut().flatten() {
                let personal = marks.is_personal_field(field.described.reference.as_str());
                field.personal = Some(personal);
            }
        }
        for metric in &mut self.metrics {
            let personal = marks.is_personal_metric(metric.described.reference.as_str());
            metric.personal = Some(personal);
        }
    }

    /// The references of the elements marked personal, in the order of the catalog: the fields of
    /// each dataset, then the metrics.
    pub(crate) fn personal(&self) -> Vec<&str> {
        let fields = self.datasets.iter().flat_map(|dataset| &dataset.fields);
        let fields = fields
            .flatten()
            .map(|field| (field.personal, &field.described));
        let metrics = self.metrics.iter();
        let metrics = metrics.map(|metric| (metric.personal, &metric.described));
        fields
            .chain(metrics)
            .filter(|(personal, _)| *personal == Some(true))
            .map(|(_, described)| described.reference.as_str())
            .collect()
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Document {
    #[serde(rename = "contract")]
    _contract: IgnoredAny,
    #[serde(rename = "contract_version")]
    _contract_version: IgnoredAny,
    #[serde(rename = "model_hash")]
    _model_hash: IgnoredAny,
    #[serde(rename = "security_fingerprint")]
    _security_fingerprint: IgnoredAny,
    datasets: Vec<DescribedDataset>,
    metrics: Vec<DescribedMetric>,
    #[serde(default)]
    ambiguous_paths: Vec<AmbiguousPath>,
    capabilities: Capabilities,
}

/// The only member read of the capabilities of the compiler, which say nothing of the model.
#[derive(Deserialize)]
struct Capabilities {
    compiler_version: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct DescribedDataset {
    name: NonEmptyText,
    id: Option<NonEmptyText>,
    label: Option<String>,
    description: Option<String>,
    fields: Vec<DescribedField>,
    ai_context: Option<AttributedContext>,
    business: Option<Map<String, Value>>,
    #[serde(default, rename = "sql_metrics")]
    _sql_metrics: IgnoredAny,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct DescribedField {
    reference: NonEmptyText,
    id: Option<NonEmptyText>,
    label: Option<String>,
    description: Option<String>,
    logical_type: LogicalType,
    is_time: bool,
    time_grains: Vec<String>,
    ai_context: Option<AttributedContext>,
    business: Option<Map<String, Value>>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct DescribedMetric {
    reference: NonEmptyText,
    id: Option<NonEmptyText>,
    label: Option<String>,
    description: Option<String>,
    logical_type: LogicalType,
    kind: MetricKind,
    reachable_datasets: Vec<NonEmptyText>,
    ai_context: Option<AttributedContext>,
    business: Option<Map<String, Value>>,
}

/// An `ai_context` with where Menura read it, which stops here (DIS-10.1a).
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct AttributedContext {
    value: Value,
    trust: NonEmptyText,
    #[serde(rename = "source")]
    _source: IgnoredAny,
}

impl From<AttributedContext> for AiContext {
    fn from(context: AttributedContext) -> Self {
        Self {
            value: context.value,
            trust: context.trust,
        }
    }
}

impl From<DescribedDataset> for Dataset {
    fn from(dataset: DescribedDataset) -> Self {
        Self {
            described: Described {
                reference: dataset.name,
                id: dataset.id,
                label: dataset.label,
                description: dataset.description,
                language: None,
                ai_context: dataset.ai_context.map(AiContext::from),
                business: dataset.business,
            },
            fields: Some(dataset.fields.into_iter().map(DatasetField::from).collect()),
            additional: Map::new(),
        }
    }
}

impl From<DescribedField> for DatasetField {
    fn from(field: DescribedField) -> Self {
        Self {
            described: Described {
                reference: field.reference,
                id: field.id,
                label: field.label,
                description: field.description,
                language: None,
                ai_context: field.ai_context.map(AiContext::from),
                business: field.business,
            },
            logical_type: field.logical_type,
            personal: None,
            is_time: Some(field.is_time),
            grains: Some(field.time_grains),
            additional: Map::new(),
        }
    }
}

impl From<DescribedMetric> for Metric {
    fn from(metric: DescribedMetric) -> Self {
        Self {
            described: Described {
                reference: metric.reference,
                id: metric.id,
                label: metric.label,
                description: metric.description,
                language: None,
                ai_context: metric.ai_context.map(AiContext::from),
                business: metric.business,
            },
            logical_type: Some(metric.logical_type),
            personal: None,
            kind: Some(metric.kind),
            reachable_datasets: Some(metric.reachable_datasets),
            additional: Map::new(),
        }
    }
}
