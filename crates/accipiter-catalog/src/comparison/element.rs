//! The catalog of a user as the search reads it (DIS-4.1, DIS-4.2b).

use std::collections::{BTreeMap, HashMap};
use std::fmt;

use super::folding::{folded, words};

/// The kind of an element, in the order of DIS-4.3.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum ElementKind {
    /// `dataset`.
    Dataset,
    /// `field`.
    Field,
    /// `metric`.
    Metric,
}

/// Where a text of an element is, from best to worst (DIS-4.2b).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Place {
    /// `name`: the reference, or a label in any language.
    Name,
    /// `synonym`.
    Synonym,
    /// `description`.
    Description,
    /// `ai_context`: any other text of its `value`.
    AiContext,
}

/// The texts of a catalog, ready to be searched: each different word once, however many
/// elements have it, so that a searched word is compared with it once.
#[derive(Default)]
pub struct SearchedCatalog {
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
    pub fn add<'a>(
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

    /// The different words.
    pub(super) fn words(&self) -> &[String] {
        &self.words
    }

    /// The elements, in the order in which they were added.
    pub(super) fn elements(&self) -> &[SearchedElement] {
        &self.elements
    }
}

impl fmt::Debug for SearchedCatalog {
    /// Shows nothing of the catalog of the user (ENG-3.10).
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("SearchedCatalog(..)")
    }
}
