//! The models this replica has loaded, kept between requests: a model is loaded once, not for
//! each request that reads it.

use std::fmt;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError, Weak};

use accipiter_ports::{ActiveModel, CatalogDocuments, ModelVersion};
use aws_lc_rs::digest::{SHA256, SHA256_OUTPUT_LEN, digest};
use menura_core::{LoadOptions, load};

use crate::inputs::LoadedModel;
use crate::shared::Shared;

/// How many loaded models are kept: enough for the active model and those the sessions still
/// pin, each over the catalog schema of its publication.
pub const MAX_LOADED_MODELS: usize = 4;

/// What a loaded model depends on: the version of the model, which is the hash of its content,
/// and the SHA-256 of the catalog schema document it is loaded against.
#[derive(Clone, PartialEq, Eq)]
pub(crate) struct Key {
    version: ModelVersion,
    schema: [u8; SHA256_OUTPUT_LEN],
}

impl Key {
    pub(crate) fn new(version: &ModelVersion, catalog: &CatalogDocuments) -> Self {
        let mut schema = [0; SHA256_OUTPUT_LEN];
        schema.copy_from_slice(digest(&SHA256, catalog.schema()).as_ref());
        Self {
            version: version.clone(),
            schema,
        }
    }
}

/// How many models that do not load are remembered: enough for the previous model of the active
/// one and those of a few sessions, which may stay unreadable for as long as they are pinned.
const MAX_FAILED_MODELS: usize = 16;

/// That Menura does not load a model.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct DoesNotLoad;

/// The loaded models, at most [`MAX_LOADED_MODELS`]; the least recently used leaves first, and
/// only once another one is loaded. The compiler, the describer and the table of personal-data
/// marks share one, and simultaneous requests for a model that is missing load it once: the
/// others wait for it.
///
/// A model is kept with what its elements read, once computed, and without catalog state, because a state may change while the schema does not:
/// each request adds that of its publication. Of a model that does not load only that is
/// remembered, for the last few of them: the version is the hash of the content, so the same
/// model never loads later.
pub struct LoadedModels<M = LoadedModel> {
    models: Arc<Mutex<Models<M>>>,
    loads: Arc<AtomicUsize>,
    /// How many times what the elements of a model read was computed.
    computations: Arc<AtomicUsize>,
}

/// What is known of each model.
struct Models<M> {
    /// The most recently used first.
    loaded: Vec<(Key, M)>,
    /// Those that do not load, the most recently asked for first.
    failed: Vec<Key>,
    /// Those being loaded: each stays while a request holds it.
    loading: Vec<(Key, Weak<Shared<M>>)>,
}

impl<M> Default for LoadedModels<M> {
    fn default() -> Self {
        let models = Models {
            loaded: Vec::new(),
            failed: Vec::new(),
            loading: Vec::new(),
        };
        Self {
            models: Arc::new(Mutex::new(models)),
            loads: Arc::default(),
            computations: Arc::default(),
        }
    }
}

impl LoadedModels {
    /// No model loaded.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// `model` loaded against the catalog schema of `catalog`, without catalog state; `None` if
    /// Menura does not load it.
    pub(crate) fn active(
        &self,
        model: &ActiveModel,
        catalog: &CatalogDocuments,
    ) -> Option<LoadedModel> {
        self.get(&Key::new(model.version(), catalog), || {
            self.load_of(model.content().to_vec(), catalog.schema().to_vec())()
        })
    }

    /// As [`Self::active`], without holding a thread that serves other requests while the model
    /// loads.
    pub(crate) async fn active_awaited(
        &self,
        model: &ActiveModel,
        catalog: &CatalogDocuments,
    ) -> Option<LoadedModel> {
        let key = Key::new(model.version(), catalog);
        self.of_content(&key, model.content(), catalog).await
    }

    /// The model of `key`, whose content is `content` and whose catalog is `catalog`, as
    /// [`Self::active_awaited`] gives it.
    pub(crate) async fn of_content(
        &self,
        key: &Key,
        content: &[u8],
        catalog: &CatalogDocuments,
    ) -> Option<LoadedModel> {
        let loading = match self.known_or_loading(key) {
            Ok(known) => return known,
            Err(loading) => loading,
        };
        let load = self.load_of(content.to_vec(), catalog.schema().to_vec());
        loading.awaited(self.kept(key, load)).await
    }

    /// The load of the model `content` against the catalog schema `schema`.
    fn load_of(
        &self,
        content: Vec<u8>,
        schema: Vec<u8>,
    ) -> impl FnOnce() -> Option<LoadedModel> + Send + 'static {
        let computations = Arc::clone(&self.computations);
        move || {
            let handle = load(&content, &schema, None, &LoadOptions::default()).ok()?;
            Some(LoadedModel::new(handle, computations))
        }
    }

    /// How many times Menura's `dependencies` were computed since this was created: once for
    /// each model that needed them.
    #[must_use]
    pub fn dependency_computations(&self) -> usize {
        self.computations.load(Ordering::Relaxed)
    }
}

impl<M: Clone + Send + Sync + 'static> LoadedModels<M> {
    /// The outcome of the model of `key` if it was loaded before: the model, or that it
    /// does not load.
    pub(crate) fn known(&self, key: &Key) -> Option<Result<M, DoesNotLoad>> {
        self.lock().known(key)
    }

    /// The model of `key`, loaded by `load` if no request loaded it before. Nothing is locked
    /// while a model loads.
    fn get(&self, key: &Key, load: impl FnOnce() -> Option<M>) -> Option<M> {
        match self.known_or_loading(key) {
            Ok(known) => known,
            Err(loading) => loading.now(self.kept(key, load)),
        }
    }

    /// The model of `key` if its outcome is known, or else its load.
    fn known_or_loading(&self, key: &Key) -> Result<Option<M>, Arc<Shared<M>>> {
        let mut models = self.lock();
        match models.known(key) {
            Some(known) => Ok(known.ok()),
            None => Err(models.loading(key)),
        }
    }

    /// `load` of the model of `key`, counted, whose outcome is kept as soon as it ends, also when
    /// the request that began it went away.
    fn kept<L: FnOnce() -> Option<M>>(
        &self,
        key: &Key,
        load: L,
    ) -> impl FnOnce() -> Option<M> + use<L, M> {
        let (key, models) = (key.clone(), Arc::clone(&self.models));
        let loads = Arc::clone(&self.loads);
        move || {
            loads.fetch_add(1, Ordering::Relaxed);
            let model = load();
            locked(&models).keep(&key, model.as_ref());
            model
        }
    }
}

impl<M> LoadedModels<M> {
    /// How many models were loaded, those that do not load included, since this was created.
    #[must_use]
    pub fn loads(&self) -> usize {
        self.loads.load(Ordering::Relaxed)
    }

    fn lock(&self) -> MutexGuard<'_, Models<M>> {
        locked(&self.models)
    }
}

fn locked<M>(models: &Mutex<Models<M>>) -> MutexGuard<'_, Models<M>> {
    models.lock().unwrap_or_else(PoisonError::into_inner)
}

impl<M: Clone> Models<M> {
    /// The outcome of the model of `key`, if it is known, now the most recently used.
    fn known(&mut self, key: &Key) -> Option<Result<M, DoesNotLoad>> {
        if let Some(position) = self.loaded.iter().position(|(held, _)| held == key) {
            let entry = self.loaded.remove(position);
            let model = entry.1.clone();
            self.loaded.insert(0, entry);
            return Some(Ok(model));
        }
        let position = self.failed.iter().position(|held| held == key)?;
        let failed = self.failed.remove(position);
        self.failed.insert(0, failed);
        Some(Err(DoesNotLoad))
    }

    /// The load of `key` in progress, or a new one.
    fn loading(&mut self, key: &Key) -> Arc<Shared<M>> {
        self.loading
            .retain(|(_, loading)| loading.strong_count() > 0);
        let mut held = self.loading.iter().filter(|(held, _)| held == key);
        if let Some(loading) = held.find_map(|(_, loading)| loading.upgrade()) {
            return loading;
        }
        let loading = Arc::default();
        self.loading.push((key.clone(), Arc::downgrade(&loading)));
        loading
    }

    /// Keeps the outcome `model` of the load of `key`.
    fn keep(&mut self, key: &Key, model: Option<&M>) {
        if self.known(key).is_some() {
            return;
        }
        if let Some(model) = model {
            self.loaded.truncate(MAX_LOADED_MODELS - 1);
            self.loaded.insert(0, (key.clone(), model.clone()));
        } else {
            self.failed.truncate(MAX_FAILED_MODELS - 1);
            self.failed.insert(0, key.clone());
        }
    }
}

/// Only how many models are kept: a model describes the data (ENG-3.10).
impl<M> fmt::Debug for LoadedModels<M> {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        let models = self.lock();
        formatter
            .debug_struct("LoadedModels")
            .field("loaded", &models.loaded.len())
            .field("failed", &models.failed.len())
            .finish()
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Barrier;

    use super::*;

    fn key(digit: char, schema: &[u8]) -> Key {
        let version = ModelVersion::new(&digit.to_string().repeat(64)).unwrap();
        Key::new(
            &version,
            &CatalogDocuments::new(schema.to_vec(), Vec::new()),
        )
    }

    /// How many times `models` loads `key`, whose load gives `loaded`: 0 if it is held.
    fn loads_as(models: &LoadedModels<u8>, key: &Key, loaded: Option<u8>) -> usize {
        let before = models.loads();
        assert_eq!(models.get(key, || loaded), loaded);
        models.loads() - before
    }

    fn loads(models: &LoadedModels<u8>, key: &Key) -> usize {
        loads_as(models, key, Some(1))
    }

    // Covers: behavior/discover/catalog.md#29
    #[test]
    fn dis_2_5a_64_simultaneous_requests_load_a_missing_model_once() {
        let models = LoadedModels::default();
        let together = Barrier::new(64);
        std::thread::scope(|scope| {
            for _ in 0..64 {
                scope.spawn(|| {
                    together.wait();
                    let model = models.get(&key('a', b"{}"), || {
                        std::thread::sleep(std::time::Duration::from_millis(20));
                        Some(1)
                    });
                    assert_eq!(model, Some(1));
                });
            }
        });
        assert_eq!(models.loads(), 1);
    }

    #[test]
    fn rec_6_1_a_model_whose_request_went_away_is_kept_when_it_ends_to_load() {
        let models = LoadedModels::default();
        let (release, held) = std::sync::mpsc::channel::<()>();
        let (key, serving) = (key('a', b"{}"), std::thread::current().id());
        let runtime = tokio::runtime::Builder::new_current_thread()
            .build()
            .unwrap();
        runtime.block_on(async {
            let Err(loading) = models.known_or_loading(&key) else {
                panic!("nobody loaded it");
            };
            let load = models.kept(&key, move || {
                held.recv().unwrap();
                assert_ne!(std::thread::current().id(), serving);
                Some(1)
            });
            let request = tokio::spawn(async move { loading.awaited(load).await });
            // The only thread of the runtime goes on while the model loads.
            tokio::task::yield_now().await;
            request.abort();
            assert!(request.await.unwrap_err().is_cancelled());
        });
        release.send(()).unwrap();
        // The runtime waits for its blocking threads when it is dropped.
        drop(runtime);
        assert_eq!(models.known(&key), Some(Ok(1)));
        assert_eq!(models.loads(), 1);
    }

    #[test]
    fn dis_2_5a_a_model_is_loaded_again_for_another_version_or_another_catalog_schema() {
        let models = LoadedModels::default();
        for key in [key('a', b"{}"), key('b', b"{}"), key('a', b"{ }")] {
            assert_eq!(loads(&models, &key), 1);
            assert_eq!(loads(&models, &key), 0);
        }
    }

    #[test]
    fn rec_6_1_a_model_that_does_not_load_is_tried_once_and_evicts_no_loaded_one() {
        let models = LoadedModels::default();
        let good = ['a', 'b', 'c', 'd'].map(|digit| key(digit, b"{}"));
        for key in &good {
            assert_eq!(loads(&models, key), 1);
        }
        let bad = key('e', b"{}");
        assert_eq!(loads_as(&models, &bad, None), 1);
        for _ in 0..4 {
            assert_eq!(loads_as(&models, &bad, None), 0);
        }
        for key in &good {
            assert_eq!(loads(&models, key), 0);
        }
        assert_eq!(models.known(&bad), Some(Err(DoesNotLoad)));
    }

    #[test]
    fn rec_6_1_the_models_that_do_not_load_are_remembered_up_to_a_limit() {
        let models = LoadedModels::default();
        let schemas: Vec<String> = (0..=MAX_FAILED_MODELS).map(|n| n.to_string()).collect();
        for schema in &schemas {
            assert_eq!(loads_as(&models, &key('a', schema.as_bytes()), None), 1);
        }
        assert_eq!(
            format!("{models:?}"),
            "LoadedModels { loaded: 0, failed: 16 }"
        );
        assert_eq!(loads_as(&models, &key('a', schemas[1].as_bytes()), None), 0);
        assert_eq!(loads_as(&models, &key('a', schemas[0].as_bytes()), None), 1);
    }

    #[test]
    fn dis_2_5a_at_most_four_models_are_kept_and_the_least_recently_used_leaves() {
        let models = LoadedModels::default();
        for digit in ['a', 'b', 'c', 'd'] {
            assert_eq!(loads(&models, &key(digit, b"{}")), 1);
        }
        assert_eq!(loads(&models, &key('a', b"{}")), 0);
        assert_eq!(loads(&models, &key('e', b"{}")), 1);
        assert_eq!(
            format!("{models:?}"),
            "LoadedModels { loaded: 4, failed: 0 }"
        );
        for (digit, expected) in [('a', 0), ('c', 0), ('d', 0), ('e', 0), ('b', 1)] {
            assert_eq!(loads(&models, &key(digit, b"{}")), expected, "{digit}");
        }
    }
}
