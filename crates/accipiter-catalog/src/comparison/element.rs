//! An element of a catalog as the search reads it (DIS-4.1, DIS-4.2b).

use std::collections::BTreeMap;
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

/// An element of the catalog of a user: what identifies it, and the words of its texts.
#[derive(Clone, PartialEq, Eq)]
pub struct SearchedElement {
    kind: ElementKind,
    reference: String,
    /// Each different word with the best place that has it: a worse one never changes a match,
    /// because the class is the same.
    words: BTreeMap<String, Place>,
}

impl SearchedElement {
    /// The element `reference` of `kind`, with `texts`, each with its place. The reference is
    /// one of its texts without being named among them.
    pub fn new<'a>(
        kind: ElementKind,
        reference: &'a str,
        texts: impl IntoIterator<Item = (Place, &'a str)>,
    ) -> Self {
        let mut found: BTreeMap<String, Place> = BTreeMap::new();
        for (place, text) in std::iter::once((Place::Name, reference)).chain(texts) {
            for word in words(&folded(text)) {
                match found.get_mut(word) {
                    Some(best) => *best = place.min(*best),
                    None => {
                        found.insert(word.to_owned(), place);
                    }
                }
            }
        }
        Self {
            kind,
            reference: reference.to_owned(),
            words: found,
        }
    }

    /// Its kind.
    #[must_use]
    pub const fn kind(&self) -> ElementKind {
        self.kind
    }

    /// Its reference, as the catalog writes it.
    #[must_use]
    pub fn reference(&self) -> &str {
        &self.reference
    }

    /// Its different words, each with its best place.
    pub(super) const fn words(&self) -> &BTreeMap<String, Place> {
        &self.words
    }
}

impl fmt::Debug for SearchedElement {
    /// Shows nothing of the catalog of the user (ENG-3.10).
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("SearchedElement(..)")
    }
}
