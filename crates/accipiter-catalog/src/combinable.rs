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
/// square of the datasets, so each name is held once and everything else is places: a path takes
/// a few numbers and no memory of its own.
pub(crate) struct PathTable {
    names: Vec<NonEmptyText>,
    paths: Vec<NamedPath>,
    /// Where each witness ends in `steps`; it starts where the one before it ends.
    witnesses: Vec<u32>,
    /// The places in `names` of the steps of every witness, one witness after the other.
    steps: Vec<u32>,
}

/// One path: the places of its two ends in `names`, and where its witnesses end in `witnesses`.
struct NamedPath {
    from: u32,
    to: u32,
    witnesses: u32,
}

impl PathTable {
    /// The table of `ambiguous_paths`; `None` when they are too many to count.
    pub(crate) fn new(ambiguous_paths: &[AmbiguousPath]) -> Option<Self> {
        let mut names = Vec::new();
        let mut places = BTreeMap::new();
        let mut place = |name: &NonEmptyText| {
            if let Some(place) = places.get(name) {
                return Some(*place);
            }
            let place = u32::try_from(names.len()).ok()?;
            names.push(name.clone());
            places.insert(name.clone(), place);
            Some(place)
        };
        let mut paths = Vec::with_capacity(ambiguous_paths.len());
        let (mut witnesses, mut steps) = (Vec::new(), Vec::new());
        for path in ambiguous_paths {
            for witness in &path.paths {
                for step in witness {
                    steps.push(place(step)?);
                }
                witnesses.push(u32::try_from(steps.len()).ok()?);
            }
            paths.push(NamedPath {
                from: place(&path.from)?,
                to: place(&path.to)?,
                witnesses: u32::try_from(witnesses.len()).ok()?,
            });
        }
        witnesses.shrink_to_fit();
        steps.shrink_to_fit();
        Some(Self {
            names,
            paths,
            witnesses,
            steps,
        })
    }

    /// The paths whose two ends `included` accepts, in the order of Menura.
    fn between(
        &self,
        included: impl Fn(&NonEmptyText) -> bool,
    ) -> impl Iterator<Item = AmbiguousPath> {
        let included: Vec<bool> = self.names.iter().map(included).collect();
        let holds = move |place: u32| of(&included, place) == Some(&true);
        self.paths
            .iter()
            .enumerate()
            .filter(move |(_, path)| holds(path.from) && holds(path.to))
            .filter_map(|(index, path)| self.named(index, path))
    }

    /// The path `path`, the one at `index`, with its names.
    fn named(&self, index: usize, path: &NamedPath) -> Option<AmbiguousPath> {
        let before = index.checked_sub(1).and_then(|index| self.paths.get(index));
        let first = before.map_or(0, |before| before.witnesses);
        Some(AmbiguousPath {
            from: self.name(path.from)?,
            to: self.name(path.to)?,
            paths: (first..path.witnesses)
                .map(|witness| self.witness(witness))
                .collect::<Option<_>>()?,
        })
    }

    /// The names of the steps of the witness at `index`.
    fn witness(&self, index: u32) -> Option<Vec<NonEmptyText>> {
        let start = match index.checked_sub(1) {
            None => 0,
            Some(before) => *of(&self.witnesses, before)?,
        };
        let end = *of(&self.witnesses, index)?;
        let steps = usize::try_from(start).ok()?..usize::try_from(end).ok()?;
        let steps = self.steps.get(steps)?.iter();
        steps.map(|place| self.name(*place)).collect()
    }

    fn name(&self, place: u32) -> Option<NonEmptyText> {
        of(&self.names, place).cloned()
    }
}

/// The item of `items` at `place`.
fn of<T>(items: &[T], place: u32) -> Option<&T> {
    items.get(usize::try_from(place).ok()?)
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
