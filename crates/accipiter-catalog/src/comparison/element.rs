//! The catalog of a user as the search reads it (DIS-4.1, DIS-4.2b).

use std::collections::{BTreeMap, HashMap};

use accipiter_contracts::discover::{ElementKind, Place};

use super::folding::{folded, words};
use super::vocabulary::Vocabulary;

/// The texts of a catalog, ready to be searched: each different word once, however many
/// elements have it, so that a searched word is compared with it once.
pub(crate) struct SearchedCatalog {
    vocabulary: Vocabulary,
    elements: Vec<SearchedElement>,
}

/// An element: what identifies it, and its words.
pub(super) struct SearchedElement {
    pub(super) kind: ElementKind,
    pub(super) reference: String,
    /// The position of each different word, with the best place that has it: a worse one never
    /// changes a match, because the class is the same.
    pub(super) words: Vec<(usize, Place)>,
}

/// The texts of a catalog while its elements are added. What a search finds does not depend on
/// their order.
#[derive(Default)]
pub(crate) struct GatheredTexts {
    /// The number of each different word: how many there were before it.
    numbers: HashMap<String, usize>,
    elements: Vec<SearchedElement>,
}

impl GatheredTexts {
    /// Adds the element `reference` of `kind`, with `texts`, each with its place. The reference
    /// is one of its texts without being named among them.
    pub(crate) fn add<'a>(
        &mut self,
        kind: ElementKind,
        reference: &'a str,
        texts: impl IntoIterator<Item = (Place, &'a str)>,
    ) {
        let mut found: BTreeMap<usize, Place> = BTreeMap::new();
        for (place, text) in std::iter::once((Place::Name, reference)).chain(texts) {
            for word in words(&folded(text)) {
                let best = found.entry(self.number(word)).or_insert(place);
                *best = place.min(*best);
            }
        }
        self.elements.push(SearchedElement {
            kind,
            reference: reference.to_owned(),
            words: found.into_iter().collect(),
        });
    }

    /// The number of `word`, which has the next one if it is new.
    fn number(&mut self, word: &str) -> usize {
        if let Some(number) = self.numbers.get(word) {
            return *number;
        }
        let number = self.numbers.len();
        self.numbers.insert(word.to_owned(), number);
        number
    }

    /// The catalog of the elements added.
    pub(crate) fn finish(mut self) -> SearchedCatalog {
        let mut words: Vec<(String, usize)> = self.numbers.into_iter().collect();
        words.sort_unstable();
        let mut positions = vec![0; words.len()];
        for (position, (_, number)) in words.iter().enumerate() {
            if let Some(of_number) = positions.get_mut(*number) {
                *of_number = position;
            }
        }
        let every_word = self.elements.iter_mut();
        for (word, _) in every_word.flat_map(|element| &mut element.words) {
            *word = positions.get(*word).copied().unwrap_or(*word);
        }
        SearchedCatalog {
            vocabulary: Vocabulary::new(words.into_iter().map(|(word, _)| word)),
            elements: self.elements,
        }
    }
}

impl SearchedCatalog {
    /// The kind and the reference of the element at `position`, the number of those added before
    /// it.
    pub(crate) fn element(&self, position: usize) -> Option<(ElementKind, &str)> {
        let element = self.elements.get(position)?;
        Some((element.kind, &element.reference))
    }

    /// The different words, by which each element names its own.
    pub(super) const fn vocabulary(&self) -> &Vocabulary {
        &self.vocabulary
    }

    /// The elements, in the order in which they were added.
    pub(super) fn elements(&self) -> &[SearchedElement] {
        &self.elements
    }
}
