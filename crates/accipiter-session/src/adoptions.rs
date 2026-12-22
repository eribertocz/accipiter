//! The list of adopted publications in the durable place, shared by every replica and kept
//! across restarts (SES-6.6): one object per adopted publication,
//! `adoptions/<environment>/<manifest_id>.json`, holding the RFC 8785 canonical JSON of
//! `{"adopted_at", "environment", "manifest_id", "published_at"}`.
//!
//! An object is written only if absent and never rewritten or deleted, so the first replica
//! that adopts a publication fixes its `adopted_at`. The objects read are kept in memory, since
//! they never change; the manifests and catalog documents are not kept: they are read again from
//! the Mergus catalog at each lookup (MG-REQ-0257).

use std::collections::BTreeMap;
use std::sync::{Mutex, PoisonError};

use accipiter_contracts::Timestamp;
use accipiter_contracts::canonical::canonical_json;
use accipiter_ports::{
    AdoptedPublications, AdoptionEntry, AdoptionLookupError, ConditionalWrite, ListedPublication,
    ManifestId, ObjectKey, ObjectStore, PortFuture, ReadOnlyStore, UtcTimestamp,
};
use serde_json::{Map, Value};

use crate::catalog::{MergusEnvironment, Publication, read_manifest};
use crate::failure::AdoptionFailure;
use crate::tickets::{strict_json, time};

/// The folder of the list in the durable place.
pub(crate) const ADOPTIONS_FOLDER: &str = "adoptions";

/// The suffix of the key of an entry.
pub(crate) const SUFFIX: &str = ".json";

/// The list of the publications adopted in one environment, over the durable place `store`,
/// whose publications are read again from the Mergus catalog `catalog`.
pub struct AdoptionList<S, C> {
    store: S,
    catalog: C,
    environment: MergusEnvironment,
    known: Mutex<BTreeMap<ManifestId, AdoptionEntry>>,
}

impl<S: ObjectStore, C: ReadOnlyStore> AdoptionList<S, C> {
    /// The list of `environment` (`mergus.environment`) in `store`, over the catalog `catalog`.
    pub fn new(store: S, catalog: C, environment: MergusEnvironment) -> Self {
        Self {
            store,
            catalog,
            environment,
            known: Mutex::new(BTreeMap::new()),
        }
    }

    /// The Mergus catalog the publications are read from.
    pub const fn catalog(&self) -> &C {
        &self.catalog
    }

    /// The environment whose publications are listed.
    pub const fn environment(&self) -> &MergusEnvironment {
        &self.environment
    }

    /// Records that `publication` was adopted at `adopted_at`, truncated to the microsecond:
    /// its object is written only if absent (OPS-2.3). When an object is already there, it is
    /// kept unchanged and its entry is answered, with the `adopted_at` of the first replica.
    ///
    /// # Errors
    ///
    /// [`AdoptionFailure::AdoptionListUnavailable`] when the object can be neither written nor
    /// read.
    pub async fn record(
        &self,
        publication: &Publication,
        adopted_at: UtcTimestamp,
    ) -> Result<AdoptionEntry, AdoptionFailure> {
        let unavailable = AdoptionFailure::AdoptionListUnavailable;
        let id = &publication.manifest_id;
        let adopted_at = time::parse(&adopted_at.rfc3339_microseconds()).ok_or(unavailable)?;
        let entry = AdoptionEntry::new(id.clone(), adopted_at, publication.published_at.clone());
        let key = self.key(id).ok_or(unavailable)?;
        let document = self.document(&entry).ok_or(unavailable)?;
        if let Ok(ConditionalWrite::Written(_)) = self.store.create(&key, document).await {
            self.keep(entry.clone());
            return Ok(entry);
        }
        match self.entry(id).await {
            Ok(Some(stored)) => Ok(stored),
            Ok(None) | Err(_) => Err(unavailable),
        }
    }

    /// The entry of `manifest_id`, from memory or from its object.
    async fn entry(
        &self,
        manifest_id: &ManifestId,
    ) -> Result<Option<AdoptionEntry>, AdoptionLookupError> {
        if let Some(entry) = self.known().get(manifest_id) {
            return Ok(Some(entry.clone()));
        }
        let key = self
            .key(manifest_id)
            .ok_or(AdoptionLookupError::EntryCorrupt)?;
        let Some(object) = self
            .store
            .read(&key)
            .await
            .map_err(|_| AdoptionLookupError::StorageUnavailable)?
        else {
            return Ok(None);
        };
        let entry = decode(self.environment.as_str(), manifest_id, &object.bytes)
            .ok_or(AdoptionLookupError::EntryCorrupt)?;
        self.keep(entry.clone());
        Ok(Some(entry))
    }

    /// The entry with the greatest `adopted_at` not later than `at`, and between equal ones the
    /// greatest `manifest_id`, among the objects listed now (SES-4.1).
    async fn entry_at(
        &self,
        at: UtcTimestamp,
    ) -> Result<Option<AdoptionEntry>, AdoptionLookupError> {
        let folder = ObjectKey::new(&format!("{ADOPTIONS_FOLDER}/{}", self.environment.as_str()))
            .ok_or(AdoptionLookupError::EntryCorrupt)?;
        let listed = self
            .store
            .list(Some(&folder))
            .await
            .map_err(|_| AdoptionLookupError::StorageUnavailable)?;
        let mut chosen: Option<AdoptionEntry> = None;
        for id in listed
            .iter()
            .filter_map(|object| self.listed_id(&object.key))
        {
            let Some(entry) = self.entry(&id).await? else {
                continue;
            };
            let later = chosen.as_ref().is_none_or(|best| {
                (entry.adopted_at(), entry.manifest_id()) > (best.adopted_at(), best.manifest_id())
            });
            if entry.adopted_at() <= at && later {
                chosen = Some(entry);
            }
        }
        Ok(chosen)
    }

    /// The publication of `entry`, read again from the Mergus catalog.
    async fn publication(
        &self,
        entry: AdoptionEntry,
    ) -> Result<ListedPublication, AdoptionLookupError> {
        let publication = read_manifest(&self.catalog, entry.manifest_id())
            .await
            .map_err(|failure| match failure {
                AdoptionFailure::CatalogUnavailable => AdoptionLookupError::CatalogUnavailable,
                AdoptionFailure::ManifestMissing | AdoptionFailure::CatalogDocumentMissing => {
                    AdoptionLookupError::DocumentMissing
                }
                _ => AdoptionLookupError::DocumentInvalid,
            })?;
        let has_live_tables = publication.has_live_tables();
        let adopted = publication.adopted(entry.adopted_at());
        Ok(ListedPublication::new(
            entry,
            adopted,
            publication.readable_until,
            has_live_tables,
        ))
    }

    /// The publication of `entry`, if there is one.
    async fn found(
        &self,
        entry: Option<AdoptionEntry>,
    ) -> Result<Option<ListedPublication>, AdoptionLookupError> {
        match entry {
            None => Ok(None),
            Some(entry) => self.publication(entry).await.map(Some),
        }
    }

    /// The entries read so far.
    fn known(&self) -> std::sync::MutexGuard<'_, BTreeMap<ManifestId, AdoptionEntry>> {
        self.known.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Keeps `entry` in memory: an object never changes.
    fn keep(&self, entry: AdoptionEntry) {
        self.known().insert(entry.manifest_id().clone(), entry);
    }

    /// `adoptions/<environment>/<manifest_id>.json`.
    fn key(&self, manifest_id: &ManifestId) -> Option<ObjectKey> {
        ObjectKey::new(&format!(
            "{ADOPTIONS_FOLDER}/{}/{manifest_id}{SUFFIX}",
            self.environment.as_str()
        ))
    }

    /// The manifest whose entry is at `key`, or `None` for any other key.
    fn listed_id(&self, key: &ObjectKey) -> Option<ManifestId> {
        let rest = key
            .as_str()
            .strip_prefix(ADOPTIONS_FOLDER)?
            .strip_prefix('/')?
            .strip_prefix(self.environment.as_str())?
            .strip_prefix('/')?;
        ManifestId::new(rest.strip_suffix(SUFFIX)?)
    }

    /// The canonical JSON of `entry` (RFC 8785).
    fn document(&self, entry: &AdoptionEntry) -> Option<Vec<u8>> {
        let mut members = Map::new();
        members.insert(
            "adopted_at".to_owned(),
            Value::from(entry.adopted_at().rfc3339_microseconds()),
        );
        members.insert(
            "environment".to_owned(),
            Value::from(self.environment.as_str()),
        );
        members.insert(
            "manifest_id".to_owned(),
            Value::from(entry.manifest_id().as_str()),
        );
        members.insert(
            "published_at".to_owned(),
            Value::from(entry.published_at().as_str()),
        );
        canonical_json(&Value::Object(members))
            .ok()
            .map(String::into_bytes)
    }
}

/// The entry of `manifest_id` when `bytes` are its document: exactly the four members, with the
/// environment `environment`, this manifest and the instants in their form.
pub(crate) fn decode(
    environment: &str,
    manifest_id: &ManifestId,
    bytes: &[u8],
) -> Option<AdoptionEntry> {
    let members = strict_json::object(bytes)?;
    let text = |name: &str| members.get(name).and_then(Value::as_str);
    let same = text("environment")? == environment && text("manifest_id")? == manifest_id.as_str();
    let adopted_at = time::parse(text("adopted_at")?)?;
    let published_at = Timestamp::try_from(text("published_at")?.to_owned()).ok()?;
    (members.len() == 4 && same)
        .then(|| AdoptionEntry::new(manifest_id.clone(), adopted_at, published_at))
}

/// The lookup of a session in the past (SES-4.1, SES-4.2).
impl<S: ObjectStore, C: ReadOnlyStore> AdoptedPublications for AdoptionList<S, C> {
    fn by_manifest_id<'a>(
        &'a self,
        manifest_id: &'a ManifestId,
    ) -> PortFuture<'a, Result<Option<ListedPublication>, AdoptionLookupError>> {
        Box::pin(async move {
            let entry = self.entry(manifest_id).await?;
            self.found(entry).await
        })
    }

    fn by_instant(
        &self,
        at: UtcTimestamp,
    ) -> PortFuture<'_, Result<Option<ListedPublication>, AdoptionLookupError>> {
        Box::pin(async move {
            let entry = self.entry_at(at).await?;
            self.found(entry).await
        })
    }
}
