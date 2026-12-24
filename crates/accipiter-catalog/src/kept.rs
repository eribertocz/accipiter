//! The catalogs a replica keeps between requests (DIS-2.5).

use std::fmt;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError, Weak};

use accipiter_contracts::discover::{CatalogChange, DiscoverRejection, SearchBody};
use accipiter_ports::{
    CatalogKey, CatalogOutcome, CatalogSearch, Catalogs, DescribeAnswer, DescribeFailure,
    ModelDescription, ModelVersion, PortFuture, UserCatalog,
};
use serde_json::json;
use tokio::sync::OnceCell;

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
/// changes only how it is presented. Users of the same permissions share one: what a catalog
/// takes grows with the different catalogs and not with the users (CCH-8.2).
#[derive(Default)]
pub struct KeptCatalogs {
    /// The most recently used first.
    held: Mutex<Vec<Entry>>,
    /// The catalogs being made, by their keys: each stays while a request holds it.
    making: Mutex<Vec<(Digest, Weak<Making>)>>,
    search: Arc<SearchSettings>,
}

/// What the making of a catalog gave; `None` as in [`CatalogOutcome`].
type Made = Result<Option<Arc<MadeCatalog>>, DescribeFailure>;

/// One catalog while it is made.
type Making = OnceCell<Made>;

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

impl KeptCatalogs {
    /// The catalog of `key`, if it is kept.
    #[must_use]
    pub fn kept(&self, key: &CatalogKey<'_>) -> Option<Arc<dyn UserCatalog>> {
        let catalog = self.held(&Digests::of(key)?)?;
        Some(catalog)
    }

    /// The catalog that `description`, given for `key`, says; it is kept from now on. `None`
    /// when the description does not have its form.
    pub fn keep(
        &self,
        key: &CatalogKey<'_>,
        description: &ModelDescription,
    ) -> Option<Arc<dyn UserCatalog>> {
        let catalog = self.make(key.version, &Digests::of(key)?, description)?;
        Some(catalog)
    }

    /// The catalog kept for `digests`, now the most recently used.
    fn held(&self, digests: &Digests) -> Option<Arc<MadeCatalog>> {
        let mut held = self.lock();
        let position = held.iter().position(|entry| entry.key == digests.key)?;
        let entry = held.remove(position);
        let catalog = Arc::clone(&entry.catalog);
        held.insert(0, entry);
        Some(catalog)
    }

    fn make(
        &self,
        version: &ModelVersion,
        digests: &Digests,
        description: &ModelDescription,
    ) -> Option<Arc<MadeCatalog>> {
        let catalog = Arc::new(MadeCatalog::new(version, description, &self.search)?);
        Some(self.put(Entry {
            key: digests.key,
            model: digests.model,
            catalog,
        }))
    }

    /// The making of the catalog of `key` in progress, or a new one. The list is not locked
    /// while a catalog is made, and a request that is dropped leaves the making to those that
    /// wait for it.
    fn making(&self, key: Digest) -> Arc<Making> {
        let mut list = self.making.lock().unwrap_or_else(PoisonError::into_inner);
        list.retain(|(_, making)| making.strong_count() > 0);
        let mut held = list.iter().filter(|(held, _)| *held == key);
        if let Some(making) = held.find_map(|(_, making)| making.upgrade()) {
            return making;
        }
        let making = Arc::default();
        list.push((key, Arc::downgrade(&making)));
        making
    }

    /// The catalog of what `describe` gives, unless it was made meanwhile.
    async fn described(
        &self,
        version: &ModelVersion,
        digests: &Digests,
        describe: PortFuture<'_, Result<DescribeAnswer, DescribeFailure>>,
    ) -> Made {
        if let Some(kept) = self.held(digests) {
            return Ok(Some(kept));
        }
        Ok(match describe.await? {
            DescribeAnswer::Described(description) => self.make(version, digests, &description),
            DescribeAnswer::Unreadable => None,
        })
    }
}

impl Catalogs for KeptCatalogs {
    fn catalog<'a>(
        &'a self,
        key: CatalogKey<'a>,
        describe: PortFuture<'a, Result<DescribeAnswer, DescribeFailure>>,
    ) -> PortFuture<'a, CatalogOutcome> {
        Box::pin(async move {
            let Some(digests) = Digests::of(&key) else {
                return Ok(None);
            };
            if let Some(kept) = self.held(&digests) {
                return Ok(Some(kept as _));
            }
            let making = self.making(digests.key);
            let made = making.get_or_init(|| self.described(key.version, &digests, describe));
            let made = made.await.clone()?;
            Ok(made.map(|made| made as _))
        })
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

/// The digests of a key, whose values are held nowhere else.
struct Digests {
    /// Of the loaded model: its version and the schema it is loaded with.
    model: Digest,
    /// Of the loaded model, and of every role and attribute.
    key: Digest,
}

impl Digests {
    /// `None` only for a key that JSON cannot write, which no identity gives.
    fn of(key: &CatalogKey<'_>) -> Option<Self> {
        let schema = digest::hexadecimal(&digest::of_bytes(key.catalog.schema()));
        let model = digest::of_json(&json!([key.version.as_str(), schema]))?;
        let key = digest::of_json(&json!([
            digest::hexadecimal(&model),
            key.identity.roles,
            key.identity.attributes
        ]))?;
        Some(Self { model, key })
    }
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
