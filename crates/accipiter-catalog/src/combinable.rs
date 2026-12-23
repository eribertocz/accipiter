//! What can be combined with some metrics (DIS-3.2, DIS-3.3): the datasets that every one of
//! them reaches, and the ambiguous paths between those.

use std::collections::BTreeMap;

use accipiter_contracts::NonEmptyText;
use accipiter_contracts::discover::{AmbiguousPath, CombinableAnswer, CombinableBody};
use accipiter_ports::CatalogRefusal;

use crate::user_catalog::{MadeCatalog, Spoken};

/// The most ambiguous paths of one answer (DIS-3.2a).
const AMBIGUOUS_PATHS_MAX: usize = 100;

/// The ambiguous paths of a catalog, in the order of Menura. Their number can grow with the
/// square of the datasets, so each name is held once and a path is the places of its names.
pub(crate) struct PathTable {
    names: Vec<NonEmptyText>,
    paths: Vec<NamedPath>,
}

struct NamedPath {
    from: usize,
    to: usize,
    witnesses: Box<[Box<[usize]>]>,
}

impl PathTable {
    pub(crate) fn new(ambiguous_paths: &[AmbiguousPath]) -> Self {
        let mut names = Vec::new();
        let mut places = BTreeMap::new();
        let mut place = |name: &NonEmptyText| {
            *places.entry(name.clone()).or_insert_with(|| {
                names.push(name.clone());
                names.len() - 1
            })
        };
        let paths = ambiguous_paths
            .iter()
            .map(|path| NamedPath {
                from: place(&path.from),
                to: place(&path.to),
                witnesses: path
                    .paths
                    .iter()
                    .map(|witness| witness.iter().map(&mut place).collect())
                    .collect(),
            })
            .collect();
        Self { names, paths }
    }

    /// The paths whose two ends `included` accepts, in the order of Menura.
    fn between(
        &self,
        included: impl Fn(&NonEmptyText) -> bool,
    ) -> impl Iterator<Item = AmbiguousPath> {
        let included: Vec<bool> = self.names.iter().map(included).collect();
        let holds = move |place: usize| included.get(place) == Some(&true);
        self.paths
            .iter()
            .filter(move |path| holds(path.from) && holds(path.to))
            .filter_map(|path| self.named(path))
    }

    fn named(&self, path: &NamedPath) -> Option<AmbiguousPath> {
        let name = |place: &usize| self.names.get(*place).cloned();
        Some(AmbiguousPath {
            from: name(&path.from)?,
            to: name(&path.to)?,
            paths: path
                .witnesses
                .iter()
                .map(|witness| witness.iter().map(name).collect())
                .collect::<Option<_>>()?,
        })
    }
}

/// What can be combined with the metrics of `body` in `catalog`, in the language of `spoken`.
pub(crate) fn combinable(
    catalog: &MadeCatalog,
    spoken: &Spoken,
    body: &CombinableBody,
) -> Result<CombinableAnswer, CatalogRefusal> {
    let reached = reached_by_all(catalog, body)?;
    let presentation = catalog.presentation(spoken);
    let mut ambiguous_paths: Vec<AmbiguousPath> = catalog
        .paths
        .between(|name| {
            let place = catalog.dataset_place(name.as_str());
            place.and_then(|place| reached.get(place)) == Some(&true)
        })
        .take(AMBIGUOUS_PATHS_MAX + 1)
        .collect();
    let more_ambiguous_paths = ambiguous_paths.len() > AMBIGUOUS_PATHS_MAX;
    ambiguous_paths.truncate(AMBIGUOUS_PATHS_MAX);
    let datasets = catalog.datasets.iter().zip(&reached);
    Ok(CombinableAnswer {
        catalog_version: spoken.version.clone(),
        model: catalog.model.clone(),
        language: spoken.language.clone(),
        datasets: datasets
            .filter(|(_, reached)| **reached)
            .map(|(dataset, _)| presentation.dataset(dataset))
            .collect(),
        ambiguous_paths,
        more_ambiguous_paths,
    })
}

/// For each dataset of `catalog`, whether every metric of `body` reaches it. The references are
/// looked up in the order in which they came (DIS-3.1c).
fn reached_by_all(
    catalog: &MadeCatalog,
    body: &CombinableBody,
) -> Result<Vec<bool>, CatalogRefusal> {
    let mut reached = vec![true; catalog.datasets.len()];
    for (index, reference) in body.metrics().iter().enumerate() {
        let Some(metric) = catalog.metric(reference.as_str()) else {
            return Err(CatalogRefusal::NotFound {
                location: Some(CombinableBody::location(index)),
            });
        };
        let mut by_this = vec![false; reached.len()];
        for dataset in metric.reachable_datasets.iter().flatten() {
            let place = catalog.dataset_place(dataset.as_str());
            if let Some(place) = place.and_then(|place| by_this.get_mut(place)) {
                *place = true;
            }
        }
        for (all, this) in reached.iter_mut().zip(by_this) {
            *all = *all && this;
        }
    }
    Ok(reached)
}
