//! The matches of a search and their order (DIS-4.3).

use super::element::{ElementKind, Place, SearchedElement};
use super::matching::{ElementMatch, match_of};
use super::text::SearchText;
use crate::UsageTable;

/// An element that matches.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Match {
    /// The position of the element among those searched.
    pub element: usize,
    /// `matched_in`: the place of its worst word (DIS-4.5a).
    pub matched_in: Place,
}

/// What a search finds.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Found {
    /// The matches, in their order.
    pub matches: Vec<Match>,
    /// The pairs of words compared: at most the words searched times those of the elements
    /// (OPS-7.2).
    pub comparisons: u64,
}

/// The elements that match `text`: the best match first; at equal match, the more used
/// according to `usage`; then by reference and by kind (DIS-4.3).
#[must_use]
pub fn search(elements: &[SearchedElement], text: &SearchText, usage: &UsageTable) -> Found {
    let mut comparisons = 0;
    let mut matching: Vec<(&SearchedElement, ElementMatch, u64, Match)> = Vec::new();
    for (position, element) in elements.iter().enumerate() {
        let Some(found) = match_of(element, text, &mut comparisons) else {
            continue;
        };
        let Some((_, matched_in)) = found.0.first().copied() else {
            continue;
        };
        let delivered = Match {
            element: position,
            matched_in,
        };
        matching.push((element, found, used(element, usage), delivered));
    }
    matching.sort_by(
        |(one, found, uses, _), (other, other_found, other_uses, _)| {
            found
                .cmp(other_found)
                .then_with(|| other_uses.cmp(uses))
                .then_with(|| one.reference().cmp(other.reference()))
                .then_with(|| one.kind().cmp(&other.kind()))
        },
    );
    Found {
        matches: matching.into_iter().map(|(.., found)| found).collect(),
        comparisons,
    }
}

/// How often `element` was asked for; a dataset counts zero (DIS-4.4a).
fn used(element: &SearchedElement, usage: &UsageTable) -> u64 {
    match element.kind() {
        ElementKind::Dataset => 0,
        ElementKind::Field => usage.field(element.reference()),
        ElementKind::Metric => usage.metric(element.reference()),
    }
}
