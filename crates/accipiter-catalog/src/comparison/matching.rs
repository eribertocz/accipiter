//! How well an element matches the words searched (DIS-4.2a, DIS-4.2b).

use accipiter_contracts::discover::Place;

use super::element::{SearchedCatalog, SearchedElement};
use super::typo;

/// The fewest characters of a searched word that another may contain.
const MIN_CONTAINED: usize = 3;

/// How a searched word matches a word of an element, from best to worst.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(super) enum Class {
    /// Equal.
    Equal,
    /// The word of the element starts with it.
    Start,
    /// The word of the element contains it.
    Contained,
    /// A typo.
    Typo,
}

/// The match of a word: its class first, then the place.
pub(super) type WordMatch = (Class, Place);

/// The match of an element: that of each searched word, the worst first. The smaller is the
/// better.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub(super) struct ElementMatch(pub(super) Vec<WordMatch>);

/// How each searched word matches each different word of a catalog.
pub(super) struct Classes(Vec<Vec<Option<Class>>>);

impl Classes {
    /// The classes of the words `searched` over those of `catalog`.
    pub(super) fn of(searched: &[String], catalog: &SearchedCatalog) -> Self {
        let searched = searched.iter().map(|searched| {
            let length = searched.chars().count();
            let words = catalog.words().iter();
            words.map(|word| class_of(searched, length, word)).collect()
        });
        Self(searched.collect())
    }

    /// How well `element` matches, or `None` when a searched word matches none of its words.
    /// `steps` grows by one for each word of the element looked at.
    pub(super) fn match_of(
        &self,
        element: &SearchedElement,
        steps: &mut u64,
    ) -> Option<ElementMatch> {
        let mut words = Vec::with_capacity(self.0.len());
        for classes in &self.0 {
            let matching = element.words.iter().filter_map(|(word, place)| {
                *steps += 1;
                let class = classes.get(*word).copied().flatten();
                class.map(|class| (class, *place))
            });
            words.push(matching.min()?);
        }
        words.sort_unstable_by(|one, other| other.cmp(one));
        Some(ElementMatch(words))
    }
}

/// The class in which `searched`, of `length` characters, matches `word`.
fn class_of(searched: &str, length: usize, word: &str) -> Option<Class> {
    if word.starts_with(searched) {
        let equal = word.len() == searched.len();
        return Some(if equal { Class::Equal } else { Class::Start });
    }
    if length >= MIN_CONTAINED && word.contains(searched) {
        return Some(Class::Contained);
    }
    let changes = typo::tolerated(length);
    // The lengths alone tell most words apart.
    let is_typo = changes > 0
        && word.chars().count().abs_diff(length) <= changes
        && typo::within(searched.chars(), word.chars(), changes);
    is_typo.then_some(Class::Typo)
}
