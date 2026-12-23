//! The catalogs a replica keeps between requests (DIS-2.5).

use std::fmt;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use accipiter_contracts::discover::CatalogChange;
use accipiter_ports::{CatalogKey, Catalogs, ModelDescription, UserCatalog};
use serde_json::json;

use crate::description::Description;
use crate::digest::{self, Digest};
use crate::news;
use crate::user_catalog::MadeCatalog;

/// How many catalogs are kept.
pub const MAX_KEPT_CATALOGS: usize = 64;

/// The last catalogs used, at most [`MAX_KEPT_CATALOGS`]; the least recently used leaves first.
/// The lock is held only to look for one or to put one in its place, never while one is made.
///
/// Each is kept as the model description writes it, in every language at once: the language
/// changes only how it is presented. Users of the same permissions share one: what a catalog
/// takes grows with the different catalogs and not with the users (CCH-8.2).
#[derive(Default)]
pub struct KeptCatalogs {
    /// The most recently used first.
    held: Mutex<Vec<Entry>>,
}

/// One catalog, for the requests of one key.
struct Entry {
    key: Digest,
    /// The loaded model it was described from.
    model: Digest,
    catalog: Arc<MadeCatalog>,
}

impl Entry {
    /// Whether `other` holds the same catalog: of the same loaded model, and of the same version,
    /// which counts what the permissions of its user give (DIS-2.2a).
    fn is_same_catalog(&self, other: &Self) -> bool {
        self.model == other.model && self.catalog.version() == other.catalog.version()
    }
}

impl KeptCatalogs {
    /// No catalog kept.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    fn lock(&self) -> MutexGuard<'_, Vec<Entry>> {
        self.held.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Puts `entry` in the place of its key, the most recently used, and gives its catalog: the
    /// one already held if it is the same. What leaves is freed once the lock is released.
    fn put(&self, mut entry: Entry) -> Arc<MadeCatalog> {
        let mut released = Vec::new();
        let mut held = self.lock();
        if let Some(same) = held.iter().find(|other| entry.is_same_catalog(other)) {
            released.push(std::mem::replace(
                &mut entry.catalog,
                Arc::clone(&same.catalog),
            ));
        }
        if let Some(place) = held.iter().position(|other| other.key == entry.key) {
            released.push(held.remove(place).catalog);
        }
        while held.len() >= MAX_KEPT_CATALOGS
            && let Some(last) = held.pop()
        {
            released.push(last.catalog);
        }
        let catalog = Arc::clone(&entry.catalog);
        held.insert(0, entry);
        drop(held);
        drop(released);
        catalog
    }
}

impl Catalogs for KeptCatalogs {
    fn kept(&self, key: &CatalogKey<'_>) -> Option<Arc<dyn UserCatalog>> {
        let key = digest_of(key)?;
        let mut held = self.lock();
        let position = held.iter().position(|entry| entry.key == key)?;
        let entry = held.remove(position);
        let catalog = Arc::clone(&entry.catalog);
        held.insert(0, entry);
        Some(catalog)
    }

    fn keep(
        &self,
        key: &CatalogKey<'_>,
        description: &ModelDescription,
    ) -> Option<Arc<dyn UserCatalog>> {
        let catalog = Arc::new(MadeCatalog::new(key.version, description)?);
        let (Some(model), Some(key)) = (model_digest(key), digest_of(key)) else {
            return Some(catalog);
        };
        Some(self.put(Entry {
            key,
            model,
            catalog,
        }))
    }

    fn changes(
        &self,
        previous: &ModelDescription,
        current: &ModelDescription,
    ) -> Option<Vec<CatalogChange>> {
        let previous = Description::read(previous.document.bytes())?;
        let current = Description::read(current.document.bytes())?;
        Some(news::changes(&previous, &current))
    }
}

/// The digest of the loaded model of `key`: its version and the schema it is loaded with.
fn model_digest(key: &CatalogKey<'_>) -> Option<Digest> {
    let schema = digest::hexadecimal(&digest::of_bytes(key.catalog.schema()));
    digest::of_json(&json!([key.version.as_str(), schema]))
}

/// The digest of `key`: the loaded model, and every role and attribute, whose values are held
/// nowhere else.
fn digest_of(key: &CatalogKey<'_>) -> Option<Digest> {
    digest::of_json(&json!([
        digest::hexadecimal(&model_digest(key)?),
        key.identity.roles,
        key.identity.attributes
    ]))
}

/// Only how many catalogs are kept: a catalog holds what one user may see (ENG-3.10).
impl fmt::Debug for KeptCatalogs {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("KeptCatalogs")
            .field("held", &self.lock().len())
            .finish()
    }
}
