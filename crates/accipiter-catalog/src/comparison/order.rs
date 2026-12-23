//! The matches of a search and their order (DIS-4.3).

use accipiter_contracts::discover::ElementKind;

use super::element::{Place, SearchedCatalog, SearchedElement};
use super::matching::{Classes, ElementMatch};
use super::text::SearchText;
use crate::UsageTable;

/// An element that matches.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Match {
    /// The position of the element: how many were added to the catalog before it.
    pub element: usize,
    /// `matched_in`: the place of its worst word (DIS-4.5a).
    pub matched_in: Place,
}

/// What a search finds.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Found {
    /// The matches, in their order.
    pub matches: Vec<Match>,
    /// The work done: the pairs of words compared and the words of the elements looked at. It
    /// is at most twice the words searched times those of the elements (OPS-7.2).
    pub steps: u64,
}

/// An element that matches, with what orders it.
struct Ranked<'a> {
    element: &'a SearchedElement,
    found: ElementMatch,
    used: u64,
    delivered: Match,
}

/// The elements of `catalog` that match `text`: the best match first; at equal match, the more
/// used according to `usage`; then by reference and by kind (DIS-4.3).
#[must_use]
pub fn search(catalog: &SearchedCatalog, text: &SearchText, usage: &UsageTable) -> Found {
    let classes = Classes::of(text, catalog);
    let pairs = text.words().len() * catalog.words().len();
    let mut steps = u64::try_from(pairs).unwrap_or(u64::MAX);
    let mut ranked = Vec::new();
    for (position, element) in catalog.elements().iter().enumerate() {
        let Some(found) = classes.match_of(element, &mut steps) else {
            continue;
        };
        let Some((_, matched_in)) = found.0.first().copied() else {
            continue;
        };
        ranked.push(Ranked {
            element,
            found,
            used: used(element, usage),
            delivered: Match {
                element: position,
                matched_in,
            },
        });
    }
    ranked.sort_by(|one, other| {
        (one.found.cmp(&other.found))
            .then_with(|| other.used.cmp(&one.used))
            .then_with(|| one.element.reference.cmp(&other.element.reference))
            .then_with(|| one.element.kind.cmp(&other.element.kind))
    });
    Found {
        matches: ranked.into_iter().map(|ranked| ranked.delivered).collect(),
        steps,
    }
}

/// How often `element` was asked for; a dataset counts zero (DIS-4.4a).
fn used(element: &SearchedElement, usage: &UsageTable) -> u64 {
    match element.kind {
        ElementKind::Dataset => 0,
        ElementKind::Field => usage.field(&element.reference),
        ElementKind::Metric => usage.metric(&element.reference),
    }
}
