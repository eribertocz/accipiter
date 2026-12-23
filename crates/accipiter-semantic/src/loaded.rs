//! The models this replica has loaded, kept between requests: a model is loaded once, not for
//! each request that reads it.

use std::fmt;
use std::sync::{Arc, Mutex, MutexGuard, OnceLock, PoisonError};

use accipiter_ports::{ActiveModel, CatalogDocuments, ModelVersion};
use aws_lc_rs::digest::{SHA256, SHA256_OUTPUT_LEN, digest};
use menura_core::{Handle, LoadOptions, load};

/// How many loaded models are kept: enough for the active model and those the sessions still
/// pin, each over the catalog schema of its publication.
pub const MAX_LOADED_MODELS: usize = 4;

/// What a loaded model depends on: the version of the model, which is the hash of its content,
/// and the SHA-256 of the catalog schema document it is loaded against.
#[derive(Clone, PartialEq, Eq)]
struct Key {
    version: ModelVersion,
    schema: [u8; SHA256_OUTPUT_LEN],
}

impl Key {
    fn new(version: &ModelVersion, catalog: &CatalogDocuments) -> Self {
        let mut schema = [0; SHA256_OUTPUT_LEN];
        schema.copy_from_slice(digest(&SHA256, catalog.schema()).as_ref());
        Self {
            version: version.clone(),
            schema,
        }
    }
}

/// One model while it loads and once it is loaded: `None` if Menura does not load it.
type Slot<M> = Arc<OnceLock<Option<M>>>;

/// The loaded models, at most [`MAX_LOADED_MODELS`]; the least recently used leaves first. The
/// compiler, the describer and the table of personal-data marks share one, and simultaneous
/// requests for a model that is missing load it once: the others wait for it.
///
/// A handle is kept without catalog state, because a state may change while the schema does not:
/// each request adds that of its publication. A model that does not load is not kept, so that
/// content read badly once is not what every later request gets.
pub struct LoadedModels<M = Handle> {
    /// The most recently used first.
    held: Mutex<Vec<(Key, Slot<M>)>>,
}

impl<M> Default for LoadedModels<M> {
    fn default() -> Self {
        Self {
            held: Mutex::default(),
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
    pub(crate) fn active(&self, model: &ActiveModel, catalog: &CatalogDocuments) -> Option<Handle> {
        self.of_content(model.version(), model.content(), catalog)
    }

    /// The model `version`, whose content is `content`, as [`Self::active`] gives it.
    pub(crate) fn of_content(
        &self,
        version: &ModelVersion,
        content: &[u8],
        catalog: &CatalogDocuments,
    ) -> Option<Handle> {
        self.get(Key::new(version, catalog), || {
            load(content, catalog.schema(), None, &LoadOptions::default()).ok()
        })
    }

    /// The model `version` if it is already loaded against the catalog schema of `catalog`.
    pub(crate) fn held(
        &self,
        version: &ModelVersion,
        catalog: &CatalogDocuments,
    ) -> Option<Handle> {
        let key = Key::new(version, catalog);
        let slot = used(&mut self.lock(), &key)?;
        slot.get().cloned().flatten()
    }
}

impl<M: Clone> LoadedModels<M> {
    /// The model of `key`, loaded by `load` if no request loaded it before. The list is not
    /// locked while a model loads.
    fn get(&self, key: Key, load: impl FnOnce() -> Option<M>) -> Option<M> {
        let slot = self.slot(key);
        let model = slot.get_or_init(load).clone();
        if model.is_none() {
            self.lock().retain(|(_, held)| !Arc::ptr_eq(held, &slot));
        }
        model
    }

    /// The place of `key`, now the most recently used.
    fn slot(&self, key: Key) -> Slot<M> {
        let mut held = self.lock();
        used(&mut held, &key).unwrap_or_else(|| {
            let slot = Slot::default();
            held.truncate(MAX_LOADED_MODELS - 1);
            held.insert(0, (key, Arc::clone(&slot)));
            slot
        })
    }
}

impl<M> LoadedModels<M> {
    fn lock(&self) -> MutexGuard<'_, Vec<(Key, Slot<M>)>> {
        self.held.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// The place of `key` in `held`, if it has one, which becomes the most recently used.
fn used<M>(held: &mut Vec<(Key, Slot<M>)>, key: &Key) -> Option<Slot<M>> {
    let position = held.iter().position(|(held, _)| held == key)?;
    let entry = held.remove(position);
    let slot = Arc::clone(&entry.1);
    held.insert(0, entry);
    Some(slot)
}

/// Only how many models are kept: a model describes the data (ENG-3.10).
impl<M> fmt::Debug for LoadedModels<M> {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("LoadedModels")
            .field("held", &self.lock().len())
            .finish()
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Barrier;
    use std::sync::atomic::{AtomicUsize, Ordering};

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
        let count = AtomicUsize::new(0);
        let model = models.get(key.clone(), || {
            count.fetch_add(1, Ordering::SeqCst);
            loaded
        });
        assert_eq!(model, loaded);
        count.into_inner()
    }

    fn loads(models: &LoadedModels<u8>, key: &Key) -> usize {
        loads_as(models, key, Some(1))
    }

    // Covers: behavior/discover/catalog.md#29
    #[test]
    fn rec_6_1_64_simultaneous_requests_load_a_missing_model_once() {
        let models = LoadedModels::default();
        let (count, together) = (AtomicUsize::new(0), Barrier::new(64));
        std::thread::scope(|scope| {
            for _ in 0..64 {
                scope.spawn(|| {
                    together.wait();
                    let model = models.get(key('a', b"{}"), || {
                        count.fetch_add(1, Ordering::SeqCst);
                        std::thread::sleep(std::time::Duration::from_millis(20));
                        Some(1)
                    });
                    assert_eq!(model, Some(1));
                });
            }
        });
        assert_eq!(count.into_inner(), 1);
    }

    #[test]
    fn rec_6_1_a_model_is_loaded_again_for_another_version_or_another_catalog_schema() {
        let models = LoadedModels::default();
        for key in [key('a', b"{}"), key('b', b"{}"), key('a', b"{ }")] {
            assert_eq!(loads(&models, &key), 1);
            assert_eq!(loads(&models, &key), 0);
        }
    }

    #[test]
    fn rec_6_1_a_model_that_does_not_load_is_not_kept() {
        let (models, key) = (LoadedModels::default(), key('a', b"{}"));
        assert_eq!(loads_as(&models, &key, None), 1);
        assert_eq!(format!("{models:?}"), "LoadedModels { held: 0 }");
        assert_eq!(loads_as(&models, &key, Some(1)), 1);
        assert_eq!(loads_as(&models, &key, Some(1)), 0);
    }

    #[test]
    fn rec_6_1_at_most_four_models_are_kept_and_the_least_recently_used_leaves() {
        let models = LoadedModels::default();
        for digit in ['a', 'b', 'c', 'd'] {
            assert_eq!(loads(&models, &key(digit, b"{}")), 1);
        }
        assert_eq!(loads(&models, &key('a', b"{}")), 0);
        assert_eq!(loads(&models, &key('e', b"{}")), 1);
        assert_eq!(format!("{models:?}"), "LoadedModels { held: 4 }");
        for (digit, expected) in [('a', 0), ('c', 0), ('d', 0), ('e', 0), ('b', 1)] {
            assert_eq!(loads(&models, &key(digit, b"{}")), expected, "{digit}");
        }
    }
}
