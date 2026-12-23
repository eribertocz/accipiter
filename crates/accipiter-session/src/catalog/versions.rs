//! What the cache reads of the Mergus catalog: the publications marked as withdrawn (SES-6.8,
//! MG-REQ-0256) and the versions each publication introduced (CCH-6.1).

use std::collections::BTreeSet;

use accipiter_ports::{
    CatalogUnread, DataVersion, IntroducedVersions, ManifestId, PortFuture, PublicationVersions,
    PublishedTable, ReadOnlyStore,
};
use serde_json::Value;

use super::keys::{self, MergusEnvironment};
use super::read::checked_manifest;
use super::tables::{readable_until, tables};

/// The publications of one environment of the Mergus catalog, for the cache.
#[derive(Debug)]
pub struct MergusVersions<C> {
    catalog: C,
    environment: MergusEnvironment,
}

impl<C: ReadOnlyStore> MergusVersions<C> {
    /// The publications of `environment` in `catalog`.
    #[must_use]
    pub const fn new(catalog: C, environment: MergusEnvironment) -> Self {
        Self {
            catalog,
            environment,
        }
    }

    async fn read_withdrawn(&self) -> Result<Vec<ManifestId>, CatalogUnread> {
        let folder = keys::withdrawn(&self.environment).ok_or(CatalogUnread)?;
        let listed = self.catalog.list(&folder).await;
        let listed = listed.map_err(|_| CatalogUnread)?;
        let marked = listed.iter().filter_map(|key| keys::marked(&folder, key));
        Ok(marked.collect())
    }

    async fn read_introduced(
        &self,
        manifest_id: &ManifestId,
    ) -> Result<Option<IntroducedVersions>, CatalogUnread> {
        let Some(manifest) = self.manifest(manifest_id).await? else {
            return Ok(None);
        };
        let mut introduced = versions(&manifest)?;
        if let Some(previous) = manifest.get("previous_manifest_id") {
            let previous = previous.as_str().and_then(ManifestId::new);
            let previous = self.manifest(&previous.ok_or(CatalogUnread)?).await?;
            // Mergus never deletes a manifest: one that is missing cannot be read now.
            for version in versions(&previous.ok_or(CatalogUnread)?)? {
                introduced.remove(&version);
            }
        }
        Ok(Some(IntroducedVersions {
            versions: introduced.into_iter().collect(),
            readable_until: readable_until(&manifest).ok_or(CatalogUnread)?,
        }))
    }

    /// The manifest `manifest_id`, checked against its contract; `None` when there is none.
    async fn manifest(&self, manifest_id: &ManifestId) -> Result<Option<Value>, CatalogUnread> {
        let key = keys::manifest(manifest_id).ok_or(CatalogUnread)?;
        let read = self.catalog.read(&key).await.map_err(|_| CatalogUnread)?;
        read.map(|bytes| checked_manifest(&bytes, manifest_id).ok_or(CatalogUnread))
            .transpose()
    }
}

impl<C: ReadOnlyStore> PublicationVersions for MergusVersions<C> {
    fn withdrawn(&self) -> PortFuture<'_, Result<Vec<ManifestId>, CatalogUnread>> {
        Box::pin(self.read_withdrawn())
    }

    fn introduced<'a>(
        &'a self,
        manifest_id: &'a ManifestId,
    ) -> PortFuture<'a, Result<Option<IntroducedVersions>, CatalogUnread>> {
        Box::pin(self.read_introduced(manifest_id))
    }
}

/// The versions of the tables of `manifest`; a live table has none.
fn versions(manifest: &Value) -> Result<BTreeSet<DataVersion>, CatalogUnread> {
    let tables = tables(manifest).ok_or(CatalogUnread)?;
    Ok(tables
        .iter()
        .filter_map(PublishedTable::data_version)
        .collect())
}
