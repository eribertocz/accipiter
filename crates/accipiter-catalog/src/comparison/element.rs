//! The catalog of a user as the search reads it (DIS-4.1, DIS-4.2b).

use std::collections::{BTreeMap, HashMap};

use accipiter_contracts::discover::{ElementKind, Place};

use super::folding::{folded, words};

/// The texts of a catalog, ready to be searched: each different word once, however many
/// elements have it, so that a searched word is compared with it once.
#[derive(Default)]
pub(crate) struct SearchedCatalog {
    /// The different words of every element.
    words: Vec<String>,
    /// The position of each word in `words`, while elements are added.
    positions: HashMap<String, usize>,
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

impl SearchedCatalog {
    /// Adds the element `reference` of `kind`, with `texts`, each with its place. The reference
    /// is one of its texts without being named among them. What a search finds does not depend
    /// on the order in which the elements are added.
    pub(crate) fn add<'a>(
        &mut self,
        kind: ElementKind,
        reference: &'a str,
        texts: impl IntoIterator<Item = (Place, &'a str)>,
    ) {
        let mut found: BTreeMap<usize, Place> = BTreeMap::new();
        for (place, text) in std::iter::once((Place::Name, reference)).chain(texts) {
            for word in words(&folded(text)) {
                let best = found.entry(self.position(word)).or_insert(place);
                *best = place.min(*best);
            }
        }
        self.elements.push(SearchedElement {
            kind,
            reference: reference.to_owned(),
            words: found.into_iter().collect(),
        });
    }

    /// The position of `word` among the different words, where it is added if it is new.
    fn position(&mut self, word: &str) -> usize {
        if let Some(position) = self.positions.get(word) {
            return *position;
        }
        let position = self.words.len();
        self.words.push(word.to_owned());
        self.positions.insert(word.to_owned(), position);
        position
    }

    /// The kind and the reference of the element at `position`, the number of those added before
    /// it.
    pub(crate) fn element(&self, position: usize) -> Option<(ElementKind, &str)> {
        let element = self.elements.get(position)?;
        Some((element.kind, &element.reference))
    }

    /// The different words.
    pub(super) fn words(&self) -> &[String] {
        &self.words
    }

    /// The elements, in the order in which they were added.
    pub(super) fn elements(&self) -> &[SearchedElement] {
        &self.elements
    }
}
