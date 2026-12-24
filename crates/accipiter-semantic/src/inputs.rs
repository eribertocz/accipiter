//! What the elements of a model read, from Menura's `dependencies`: the relations that back each
//! dataset (DIS-6.5), the physical inputs of each field and metric (AUD-4.5) and the elements each
//! metric reads (RCP-2.6a). It depends only on the model and the catalog schema, and it takes
//! seconds for a model whose datasets relate to many others, so it is computed once for each
//! loaded model, and the path of a request computes it on no thread that serves other requests.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use accipiter_ports::DatasetSources;
use menura_core::{CompileOptions, Handle, dependencies, integrity_checks};

use crate::shared::Shared;

/// The prefix of the `object` of a dataset in Menura's `dependencies` (DEP-2).
const DATASET: &str = "dataset:";
/// The prefix of the `object` of a field in Menura's `dependencies` (DEP-2).
const FIELD: &str = "field:";
/// The prefix of the `object` of a metric in Menura's `dependencies` (DEP-2).
const METRIC: &str = "metric:";
/// The prefix of the `check_id` of a check of kind `summary` (CHK-2).
const SUMMARY_CHECK: &str = "summary:";

/// A field or a metric, with the `{source, column}` it reads.
pub(crate) type Element = (String, Vec<(String, String)>);

/// What the elements of one model read, in the order of `dependencies`.
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct ModelInputs {
    pub(crate) datasets: Arc<[DatasetSources]>,
    pub(crate) fields: Vec<Element>,
    pub(crate) metrics: Vec<Element>,
    /// The `object` of each metric, with the elements of the model it reads.
    pub(crate) metric_elements: BTreeMap<String, BTreeSet<String>>,
}

impl ModelInputs {
    /// The inputs of the model of `handle`; `None` if Menura does not give them.
    pub(crate) fn of(handle: &Handle) -> Option<Self> {
        let document = dependencies(handle).ok()?;
        let metric_elements = document.metrics.iter().map(|entry| {
            let elements = entry.model_inputs.iter().cloned().collect();
            (entry.object.clone(), elements)
        });
        let metric_elements = metric_elements.collect();
        let datasets = document.datasets.into_iter().filter_map(|entry| {
            Some(DatasetSources {
                dataset: entry.object.strip_prefix(DATASET)?.to_owned(),
                sources: entry.sources.unwrap_or_default(),
            })
        });
        let fields = document.fields.into_iter().filter_map(|entry| {
            let inputs = entry.physical_inputs.into_iter();
            Some((
                entry.object.strip_prefix(FIELD)?.to_owned(),
                inputs.map(|input| (input.source, input.column)).collect(),
            ))
        });
        let metrics = document.metrics.into_iter().filter_map(|entry| {
            let inputs = entry.physical_inputs.into_iter();
            Some((
                entry.object.strip_prefix(METRIC)?.to_owned(),
                inputs.map(|input| (input.source, input.column)).collect(),
            ))
        });
        Some(Self {
            datasets: datasets.collect(),
            fields: fields.collect(),
            metrics: metrics.collect(),
            metric_elements,
        })
    }
}

/// The base relations of each summary of a model, by the relation of the summary (CCH-2.4c).
pub(crate) type SummaryBases = BTreeMap<String, BTreeSet<String>>;

/// The bases of the summaries of the model of `handle`, from the checks of kind `summary` of
/// Menura's `integrity_checks` (CHK-3); `None` if Menura does not state one of them.
fn summary_bases(handle: &Handle) -> Option<SummaryBases> {
    let document = integrity_checks(handle, CompileOptions::default().dialect).ok()?;
    let mut bases = SummaryBases::new();
    for check in document.checks {
        if !check.check_id.starts_with(SUMMARY_CHECK) {
            continue;
        }
        let base = check.base?;
        for summary in check.sources {
            if summary != base {
                bases.entry(summary).or_default().insert(base.clone());
            }
        }
    }
    Some(bases)
}

/// A model that Menura loaded, with what its elements read once something asked for it.
#[derive(Clone)]
pub struct LoadedModel {
    pub(crate) handle: Handle,
    inputs: Arc<Shared<Arc<ModelInputs>>>,
    summary_bases: Arc<Shared<Arc<SummaryBases>>>,
    computations: Arc<AtomicUsize>,
}

impl LoadedModel {
    /// The model of `handle`, which counts in `computations` that its inputs were computed.
    pub(crate) fn new(handle: Handle, computations: Arc<AtomicUsize>) -> Self {
        Self {
            handle,
            inputs: Arc::default(),
            summary_bases: Arc::default(),
            computations,
        }
    }

    /// What its elements read, computed on this thread if it was not before.
    pub(crate) fn inputs(&self) -> Option<Arc<ModelInputs>> {
        self.inputs.now(self.computation())
    }

    /// As [`Self::inputs`], without holding a thread that serves other requests.
    pub(crate) async fn inputs_awaited(&self) -> Option<Arc<ModelInputs>> {
        self.inputs.awaited(self.computation()).await
    }

    /// The bases of its summaries, computed once and without holding a thread that serves other
    /// requests.
    pub(crate) async fn summary_bases_awaited(&self) -> Option<Arc<SummaryBases>> {
        let handle = self.handle.clone();
        let computed = move || summary_bases(&handle).map(Arc::new);
        self.summary_bases.awaited(computed).await
    }

    fn computation(&self) -> impl FnOnce() -> Option<Arc<ModelInputs>> + Send + 'static {
        let (handle, computations) = (self.handle.clone(), Arc::clone(&self.computations));
        move || {
            computations.fetch_add(1, Ordering::Relaxed);
            ModelInputs::of(&handle).map(Arc::new)
        }
    }
}
