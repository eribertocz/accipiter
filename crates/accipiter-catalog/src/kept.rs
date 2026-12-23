//! The catalogs a replica keeps between requests (DIS-2.5).

use std::fmt;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use accipiter_contracts::discover::{CatalogChange, DiscoverRejection, SearchBody};
use accipiter_ports::{CatalogKey, CatalogSearch, Catalogs, ModelDescription, UserCatalog};
use serde_json::json;

use crate::description::Description;
use crate::digest::{self, Digest};
use crate::news;
use crate::search::SearchSettings;
use crate::user_catalog::MadeCatalog;

/// How many catalogs are kept.
pub const MAX_KEPT_CATALOGS: usize = 64;

/// The last catalogs used, at most [`MAX_KEPT_CATALOGS`]; the least recently used leaves first.
/// The lock is held only to look for one or to put one in its place, never while one is made.
///
/// Each is kept as the model description writes it, in every language at once: the language
/// changes only how it is presented.
#[derive(Default)]
pub struct KeptCatalogs {
    /// The most recently used first.
    held: Mutex<Vec<(Digest, Arc<MadeCatalog>)>>,
    search: Arc<SearchSettings>,
}

impl KeptCatalogs {
    /// No catalog kept, whose searches have no usage and the default limits.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// No catalog kept, whose searches are as `search` says.
    #[must_use]
    pub fn searched(search: SearchSettings) -> Self {
        Self {
            search: Arc::new(search),
            ..Self::default()
        }
    }

    fn lock(&self) -> MutexGuard<'_, Vec<(Digest, Arc<MadeCatalog>)>> {
        self.held.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Puts `catalog` in the place of `key`, the most recently used.
    fn put(&self, key: Digest, catalog: Arc<MadeCatalog>) {
        let mut held = self.lock();
        held.retain(|(other, _)| *other != key);
        held.truncate(MAX_KEPT_CATALOGS - 1);
        held.insert(0, (key, catalog));
    }
}

impl Catalogs for KeptCatalogs {
    fn kept(&self, key: &CatalogKey<'_>) -> Option<Arc<dyn UserCatalog>> {
        let key = digest_of(key)?;
        let mut held = self.lock();
        let position = held.iter().position(|(other, _)| *other == key)?;
        let entry = held.remove(position);
        let catalog = Arc::clone(&entry.1);
        held.insert(0, entry);
        Some(catalog)
    }

    fn keep(
        &self,
        key: &CatalogKey<'_>,
        description: &ModelDescription,
    ) -> Option<Arc<dyn UserCatalog>> {
        let catalog = Arc::new(MadeCatalog::new(key.version, description, &self.search)?);
        if let Some(key) = digest_of(key) {
            self.put(key, Arc::clone(&catalog));
        }
        Some(catalog)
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

    fn check_search(&self, body: &SearchBody) -> Result<CatalogSearch, DiscoverRejection> {
        self.search.check(body)
    }
}

/// The digest of `key`: the loaded model, and every role and attribute, whose values are held
/// nowhere else.
fn digest_of(key: &CatalogKey<'_>) -> Option<Digest> {
    digest::of_json(&json!([
        key.version.as_str(),
        digest::hexadecimal(&digest::of_bytes(key.catalog.schema())),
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
