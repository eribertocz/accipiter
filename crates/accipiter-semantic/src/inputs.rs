//! What the elements of a model read, from Menura's `dependencies`: the relations that back each
//! dataset (DIS-6.5) and the physical inputs of each field and metric (AUD-4.5). It depends only
//! on the model and the catalog schema, and it takes seconds for a model whose datasets relate to
//! many others, so it is computed once for each loaded model and never on a thread that serves
//! other requests.

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, OnceLock};

use accipiter_ports::DatasetSources;
use menura_core::{Handle, dependencies};
use tokio::runtime;
use tokio::sync::OnceCell;

/// The prefix of the `object` of a dataset in Menura's `dependencies` (DEP-2).
const DATASET: &str = "dataset:";
/// The prefix of the `object` of a field in Menura's `dependencies` (DEP-2).
const FIELD: &str = "field:";
/// The prefix of the `object` of a metric in Menura's `dependencies` (DEP-2).
const METRIC: &str = "metric:";

/// A field or a metric, with the `{source, column}` it reads.
pub(crate) type Element = (String, Vec<(String, String)>);

/// What the elements of one model read, in the order of `dependencies`.
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct ModelInputs {
    pub(crate) datasets: Arc<[DatasetSources]>,
    pub(crate) fields: Vec<Element>,
    pub(crate) metrics: Vec<Element>,
}

impl ModelInputs {
    /// The inputs of the model of `handle`; `None` if Menura does not give them.
    pub(crate) fn of(handle: &Handle) -> Option<Self> {
        let document = dependencies(handle).ok()?;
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
        })
    }
}

/// A value computed once, whoever asks for it first; `None` when it cannot be computed.
pub(crate) struct Shared<T> {
    computed: OnceLock<Option<Arc<T>>>,
    /// That the computation on a blocking thread ended. It is apart from the value so that a
    /// request that goes away leaves its computation to those that come later.
    awaited: OnceCell<()>,
}

impl<T> Default for Shared<T> {
    fn default() -> Self {
        Self {
            computed: OnceLock::new(),
            awaited: OnceCell::new(),
        }
    }
}

impl<T: Send + Sync + 'static> Shared<T> {
    /// The value, computed by `compute` on this thread if nobody computed it before.
    fn now(&self, compute: impl FnOnce() -> Option<T>) -> Option<Arc<T>> {
        self.computed
            .get_or_init(|| compute().map(Arc::new))
            .clone()
    }

    /// The value, computed by `compute` on a blocking thread if nobody computed it before: who
    /// awaits it holds no thread meanwhile. Outside a runtime it is computed on this thread.
    async fn awaited(
        self: &Arc<Self>,
        compute: impl FnOnce() -> Option<T> + Send + 'static,
    ) -> Option<Arc<T>> {
        if let Some(computed) = self.computed.get() {
            return computed.clone();
        }
        let Ok(runtime) = runtime::Handle::try_current() else {
            return self.now(compute);
        };
        let ended = self.awaited.get_or_try_init(|| {
            let shared = Arc::clone(self);
            runtime.spawn_blocking(move || {
                shared.now(compute);
            })
        });
        ended.await.ok()?;
        self.computed.get().cloned().flatten()
    }
}

/// A model that Menura loaded, with what its elements read once something asked for it.
#[derive(Clone)]
pub struct LoadedModel {
    pub(crate) handle: Handle,
    inputs: Arc<Shared<ModelInputs>>,
    computations: Arc<AtomicUsize>,
}

impl LoadedModel {
    /// The model of `handle`, which counts in `computations` that its inputs were computed.
    pub(crate) fn new(handle: Handle, computations: Arc<AtomicUsize>) -> Self {
        Self {
            handle,
            inputs: Arc::default(),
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

    fn computation(&self) -> impl FnOnce() -> Option<ModelInputs> + Send + 'static {
        let (handle, computations) = (self.handle.clone(), Arc::clone(&self.computations));
        move || {
            computations.fetch_add(1, Ordering::Relaxed);
            ModelInputs::of(&handle)
        }
    }
}

#[cfg(test)]
mod tests {
    use std::sync::mpsc;
    use std::thread;

    use super::*;

    fn runtime() -> runtime::Runtime {
        runtime::Builder::new_current_thread().build().unwrap()
    }

    #[test]
    fn dis_6_5_who_waits_for_the_computation_holds_no_thread() {
        let shared = Arc::new(Shared::default());
        let (release, held) = mpsc::channel::<()>();
        runtime().block_on(async {
            let waiting = tokio::spawn({
                let shared = Arc::clone(&shared);
                async move {
                    let compute = move || held.recv().ok().map(|()| thread::current().id());
                    shared.awaited(compute).await
                }
            });
            // The only thread of the runtime goes on while the value is computed.
            tokio::task::yield_now().await;
            assert!(!waiting.is_finished());
            release.send(()).unwrap();
            let computed = waiting.await.unwrap().unwrap();
            assert_ne!(*computed, thread::current().id());
        });
    }

    #[test]
    fn dis_6_5_a_request_that_goes_away_leaves_its_computation_to_the_next() {
        let shared = Arc::new(Shared::default());
        let (release, held) = mpsc::channel::<()>();
        runtime().block_on(async {
            let first = tokio::spawn({
                let shared = Arc::clone(&shared);
                async move { shared.awaited(move || held.recv().ok().map(|()| 1)).await }
            });
            tokio::task::yield_now().await;
            first.abort();
            assert!(first.await.unwrap_err().is_cancelled());
            release.send(()).unwrap();
            // A second computation would give 2, or be lost with the first one.
            while shared.computed.get().is_none() {
                tokio::task::yield_now().await;
            }
            assert_eq!(shared.awaited(|| Some(2)).await.as_deref(), Some(&1));
        });
    }

    #[test]
    fn dis_6_5_a_value_that_cannot_be_computed_is_tried_once_also_without_a_runtime() {
        let shared: Arc<Shared<u8>> = Arc::default();
        let mut context = std::task::Context::from_waker(std::task::Waker::noop());
        let mut outside = std::pin::pin!(shared.awaited(|| None));
        assert!(outside.as_mut().poll(&mut context).is_ready());
        assert_eq!(shared.now(|| Some(1)), None);
    }
}
