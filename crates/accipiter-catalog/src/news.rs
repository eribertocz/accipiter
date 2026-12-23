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
        previous.datasets.iter().collect(),
        current.datasets.iter().collect(),
        |dataset: &Dataset| &dataset.described,
        // A dataset is not changed because one of its fields is.
        |one, other| one.described == other.described,
    );
    changes.extend(compare(
        ElementKind::Field,
        fields(previous),
        fields(current),
        |field: &DatasetField| &field.described,
        |one, other| one == other,
    ));
    changes.extend(compare(
        ElementKind::Metric,
        previous.metrics.iter().collect(),
        current.metrics.iter().collect(),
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

/// The changes of the elements of one kind. An element is paired with the previous one of the
/// same `id`, whatever its reference; if there is none, with the one of the same reference,
/// unless the two have different `id`, which makes them two elements.
fn compare<T>(
    kind: ElementKind,
    previous: Vec<&T>,
    current: Vec<&T>,
    described: impl Fn(&T) -> &Described,
    equal: impl Fn(&T, &T) -> bool,
) -> Vec<CatalogChange> {
    let change = |element: &T, change, previous_reference| CatalogChange {
        kind,
        reference: described(element).reference.clone(),
        change,
        previous_reference,
    };
    let id = |element: &&T| described(element).id.clone();
    let mut left: BTreeMap<_, _> = previous
        .iter()
        .map(|element| (&described(element).reference, *element))
        .collect();
    let by_id: BTreeMap<_, _> = previous
        .iter()
        .filter_map(|element| Some((id(element)?, *element)))
        .collect();
    let mut changes = Vec::new();
    let mut unpaired = Vec::new();
    for element in current {
        let Some(before) = id(&element).and_then(|id| by_id.get(&id)) else {
            unpaired.push(element);
            continue;
        };
        let reference = &described(before).reference;
        left.remove(reference);
        if *reference != described(element).reference {
            changes.push(change(
                element,
                ChangeKind::Renamed,
                Some(reference.clone()),
            ));
        } else if !equal(before, element) {
            changes.push(change(element, ChangeKind::Changed, None));
        }
    }
    for element in unpaired {
        let reference = &described(element).reference;
        let same = |before: &&T| id(before).is_none() || id(&element).is_none();
        match left.get(reference).copied().filter(same) {
            None => changes.push(change(element, ChangeKind::Added, None)),
            Some(before) => {
                left.remove(reference);
                if !equal(before, element) {
                    changes.push(change(element, ChangeKind::Changed, None));
                }
            }
        }
    }
    changes.extend(
        left.into_values()
            .map(|gone| change(gone, ChangeKind::Removed, None)),
    );
    changes
}
