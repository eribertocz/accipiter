//! How well an element matches the words searched (DIS-4.2a, DIS-4.2b).

use super::element::{Place, SearchedElement};
use super::text::{SearchText, SearchedWord};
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

/// How well `element` matches `text`, or `None` when a searched word matches none of its words.
/// `comparisons` grows by one for each pair of words compared.
pub(super) fn match_of(
    element: &SearchedElement,
    text: &SearchText,
    comparisons: &mut u64,
) -> Option<ElementMatch> {
    let searched = text.words().iter();
    let words: Option<Vec<_>> = searched
        .map(|word| best_match(element, word, comparisons))
        .collect();
    words.map(|mut words| {
        words.sort_unstable_by(|one, other| other.cmp(one));
        ElementMatch(words)
    })
}

/// The best match of `searched` among the words of `element`.
fn best_match(
    element: &SearchedElement,
    searched: &SearchedWord,
    comparisons: &mut u64,
) -> Option<WordMatch> {
    // Each word is in the element once, so an equal one is the best match.
    if let Some(place) = element.words().get(&searched.text) {
        *comparisons += 1;
        return Some((Class::Equal, *place));
    }
    let compared = element.words().iter().filter_map(|(word, place)| {
        *comparisons += 1;
        class_of(searched, word).map(|class| (class, *place))
    });
    compared.min()
}

/// The class in which `searched` matches the different word `word`.
fn class_of(searched: &SearchedWord, word: &str) -> Option<Class> {
    if word.starts_with(&searched.text) {
        return Some(Class::Start);
    }
    if searched.characters.len() >= MIN_CONTAINED && word.contains(&searched.text) {
        return Some(Class::Contained);
    }
    typo::is_typo(&searched.characters, word).then_some(Class::Typo)
}
