//! What changed between two descriptions for the same security context (DIS-8.3a). It cannot
//! name an element the user sees in neither of them, and it never says why one is gone
//! (DIS-8.4).

use std::collections::BTreeMap;

use accipiter_contracts::discover::{CatalogChange, ChangeKind, ElementKind};
use accipiter_contracts::documents::catalog::{Dataset, DatasetField, Described, Metric};

use crate::description::Description;

/// The changes from `previous` to `current`: datasets, fields and metrics, by reference in each,
/// and at an equal reference in the order of [`ChangeKind`].
pub(crate) fn changes(previous: &Description, current: &Description) -> Vec<CatalogChange> {
    let mut changes = compare(
        ElementKind::Dataset,
        &previous.datasets.iter().collect::<Vec<_>>(),
        &current.datasets.iter().collect::<Vec<_>>(),
        |dataset: &Dataset| &dataset.described,
        // A dataset is not changed because one of its fields is.
        |one, other| one.described == other.described,
    );
    changes.extend(compare(
        ElementKind::Field,
        &fields(previous),
        &fields(current),
        |field: &DatasetField| &field.described,
        |one, other| one == other,
    ));
    changes.extend(compare(
        ElementKind::Metric,
        &previous.metrics.iter().collect::<Vec<_>>(),
        &current.metrics.iter().collect::<Vec<_>>(),
        |metric: &Metric| &metric.described,
        |one, other| one == other,
    ));
    changes.sort_by(|one, other| {
        let order = |change: &CatalogChange| (change.kind, change.reference.clone(), change.change);
        order(one).cmp(&order(other))
    });
    changes
}

fn fields(description: &Description) -> Vec<&DatasetField> {
    let datasets = description.datasets.iter();
    datasets
        .flat_map(|dataset| dataset.fields.iter().flatten())
        .collect()
}

/// The changes of the elements of one kind.
fn compare<T>(
    kind: ElementKind,
    previous: &[&T],
    current: &[&T],
    described: impl Fn(&T) -> &Described,
    equal: impl Fn(&T, &T) -> bool,
) -> Vec<CatalogChange> {
    let change = |element: &T, change, previous_reference| CatalogChange {
        kind,
        reference: described(element).reference.clone(),
        change,
        previous_reference,
    };
    let Pairs { paired, removed } = pairs(previous, current, &described);
    let mut changes: Vec<CatalogChange> = paired
        .into_iter()
        .filter_map(|(before, element)| {
            let Some(before) = before else {
                return Some(change(element, ChangeKind::Added, None));
            };
            let reference = &described(before).reference;
            if *reference != described(element).reference {
                let reference = Some(reference.clone());
                return Some(change(element, ChangeKind::Renamed, reference));
            }
            (!equal(before, element)).then(|| change(element, ChangeKind::Changed, None))
        })
        .collect();
    let removed = removed.into_iter();
    changes.extend(removed.map(|element| change(element, ChangeKind::Removed, None)));
    changes
}

/// Each element of now with the one it was before, if it was there, and those that are gone.
struct Pairs<'a, T> {
    paired: Vec<(Option<&'a T>, &'a T)>,
    removed: Vec<&'a T>,
}

/// Pairs each element of `current` with the one of `previous` of the same `id`, whatever its
/// reference; if there is none, with the one of the same reference, unless the two have
/// different `id`, which makes them two elements.
fn pairs<'a, T>(
    previous: &[&'a T],
    current: &[&'a T],
    described: impl Fn(&T) -> &Described,
) -> Pairs<'a, T> {
    let id = |element: &T| described(element).id.clone();
    let mut left: BTreeMap<_, _> = previous
        .iter()
        .map(|element| (described(element).reference.clone(), *element))
        .collect();
    let by_id: BTreeMap<_, _> = previous
        .iter()
        .filter_map(|element| Some((id(element)?, *element)))
        .collect();
    let mut paired = Vec::new();
    let mut unpaired = Vec::new();
    for element in current {
        match id(element).and_then(|id| by_id.get(&id)) {
            Some(before) => {
                left.remove(&described(before).reference);
                paired.push((Some(*before), *element));
            }
            None => unpaired.push(*element),
        }
    }
    for element in unpaired {
        let reference = &described(element).reference;
        let before = left.get(reference).copied();
        let before = before.filter(|before| id(before).is_none() || id(element).is_none());
        if before.is_some() {
            left.remove(reference);
        }
        paired.push((before, element));
    }
    Pairs {
        paired,
        removed: left.into_values().collect(),
    }
}
