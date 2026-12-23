//! The searched text of each search, checked against its limits (DIS-4.2a, DIS-4.5, DIS-9.4a).
//! Neither shows its text in its `Debug` form: a searched text may be personal data (DIS-4.6).

use std::collections::BTreeSet;
use std::fmt;

use super::folding::{folded, words};

/// The fewest letters or digits in the text of a search by value (DIS-9.4a).
const MIN_VALUE_CHARACTERS: usize = 2;

/// The limits of a searched text (DIS-4.5).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SearchLimits {
    /// The characters of the text, `search_max_chars`.
    pub characters: usize,
    /// Its different words.
    pub words: usize,
}

impl Default for SearchLimits {
    fn default() -> Self {
        Self {
            characters: 200,
            words: 10,
        }
    }
}

/// Why a searched text is refused.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SearchTextRefused {
    /// It has no word, or too few letters and digits for a search by value:
    /// `ACC_DIS_REQUEST_INVALID` on `/text`.
    TooFewCharacters,
    /// It is beyond one of the [`SearchLimits`]: `ACC_DIS_SEARCH_TOO_LONG`.
    TooLong,
}

/// The text of a search of the catalog: its different words, in the order of their code points.
#[derive(Clone, PartialEq, Eq)]
pub struct SearchText(Vec<SearchedWord>);

/// One word searched.
#[derive(Clone, PartialEq, Eq)]
pub(super) struct SearchedWord {
    pub(super) text: String,
    pub(super) characters: Vec<char>,
}

impl SearchText {
    /// The words of `text`, within `limits`.
    ///
    /// # Errors
    ///
    /// [`SearchTextRefused`] when it is too long or has no word.
    pub fn new(text: &str, limits: SearchLimits) -> Result<Self, SearchTextRefused> {
        let folded = folded_within(text, limits)?;
        let different: BTreeSet<_> = words(&folded).collect();
        if different.is_empty() {
            return Err(SearchTextRefused::TooFewCharacters);
        }
        let searched = different.into_iter().map(|word| SearchedWord {
            text: word.to_owned(),
            characters: word.chars().collect(),
        });
        Ok(Self(searched.collect()))
    }

    /// The words.
    pub(super) fn words(&self) -> &[SearchedWord] {
        &self.0
    }
}

/// The text of a search by value, which a value must contain, spaces included (DIS-9.4b).
#[derive(Clone, PartialEq, Eq)]
pub struct ValueText(String);

impl ValueText {
    /// The text `text`, within `limits`.
    ///
    /// # Errors
    ///
    /// [`SearchTextRefused`] when it is too long or has fewer than 2 letters or digits.
    pub fn new(text: &str, limits: SearchLimits) -> Result<Self, SearchTextRefused> {
        let folded = folded_within(text, limits)?;
        let counted = folded
            .chars()
            .filter(|character| character.is_alphanumeric());
        if counted.count() < MIN_VALUE_CHARACTERS {
            return Err(SearchTextRefused::TooFewCharacters);
        }
        Ok(Self(folded))
    }

    /// Whether `value` contains the text.
    #[must_use]
    pub fn matches(&self, value: &str) -> bool {
        folded(value).contains(&self.0)
    }
}

/// `text` as it is compared, once it is within `limits`. The characters are counted before any
/// other work.
fn folded_within(text: &str, limits: SearchLimits) -> Result<String, SearchTextRefused> {
    if text.chars().nth(limits.characters).is_some() {
        return Err(SearchTextRefused::TooLong);
    }
    let folded = folded(text);
    let different: BTreeSet<_> = words(&folded).collect();
    if different.len() > limits.words {
        return Err(SearchTextRefused::TooLong);
    }
    Ok(folded)
}

impl fmt::Debug for SearchText {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("SearchText(..)")
    }
}

impl fmt::Debug for ValueText {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("ValueText(..)")
    }
}
