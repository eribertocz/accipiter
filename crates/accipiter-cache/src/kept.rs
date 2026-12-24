//! The versions of the kept publications (CCH-5.2): the publications a request may still pin, as
//! the requests of this replica pinned them.

use std::collections::{BTreeMap, HashSet};

use accipiter_ports::{AdoptedPublication, DataVersion, DataVersions, ManifestId, UtcTimestamp};

/// A publication while a request may pin it.
#[derive(Debug)]
struct Kept {
    adopted_at: UtcTimestamp,
    readable_until: UtcTimestamp,
    versions: Vec<DataVersion>,
}

/// The kept publications this replica knows, and the versions they have.
#[derive(Debug, Default)]
pub(crate) struct KeptVersions {
    publications: BTreeMap<ManifestId, Kept>,
    versions: HashSet<DataVersion>,
}

impl KeptVersions {
    /// Takes note of `publication`; `false` when it was known or states no manifest.
    pub(crate) fn note(&mut self, publication: &AdoptedPublication) -> bool {
        let id = publication.manifest_id();
        if self.publications.contains_key(id) {
            return false;
        }
        let Some(manifest) = publication.manifest() else {
            return false;
        };
        let versions = manifest.tables.iter().filter_map(|table| {
            Some(DataVersion {
                table: table.name.clone(),
                token: table.version()?.to_owned(),
            })
        });
        let kept = Kept {
            adopted_at: publication.adopted_at(),
            readable_until: manifest.readable_until,
            versions: versions.collect(),
        };
        self.versions.extend(kept.versions.iter().cloned());
        self.publications.insert(id.clone(), kept);
        true
    }

    /// Forgets the publications whose rollback window ended at `now`, except the last adopted,
    /// which is offered until another replaces it; whether one was forgotten.
    pub(crate) fn expire(&mut self, now: UtcTimestamp) -> bool {
        let last = self.publications.values().map(|kept| kept.adopted_at).max();
        let before = self.publications.len();
        self.publications
            .retain(|_, kept| now < kept.readable_until || Some(kept.adopted_at) == last);
        let forgotten = self.publications.len() < before;
        if forgotten {
            let kept = self.publications.values();
            self.versions = kept
                .flat_map(|kept| kept.versions.iter().cloned())
                .collect();
        }
        forgotten
    }

    /// Whether a kept publication has each of `versions`.
    pub(crate) fn have(&self, versions: &DataVersions) -> bool {
        let mut versions = versions.as_slice().iter();
        versions.all(|version| self.versions.contains(version))
    }

    /// The publications it knows.
    #[cfg(test)]
    pub(crate) fn publications(&self) -> usize {
        self.publications.len()
    }
}
