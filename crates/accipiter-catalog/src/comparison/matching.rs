//! How well an element matches the words searched (DIS-4.2a, DIS-4.2b).

use accipiter_contracts::discover::Place;

use super::element::{SearchedCatalog, SearchedElement};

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
    /// The classes of the words `searched` over those of `catalog`. `steps` grows with the
    /// work, as [`Vocabulary::classes`](super::vocabulary::Vocabulary::classes) says.
    pub(super) fn of(searched: &[String], catalog: &SearchedCatalog, steps: &mut u64) -> Self {
        let classes = |searched: &String| catalog.vocabulary().classes(searched, steps);
        Self(searched.iter().map(classes).collect())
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
