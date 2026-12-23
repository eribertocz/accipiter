//! The searched text of each search, checked against its limits (DIS-4.2a, DIS-4.5, DIS-9.4a).

use std::collections::BTreeSet;
use std::fmt;

use accipiter_contracts::discover::DiscoverRejection;
use accipiter_ports::DiscoverSettings;

use super::folding::{folded, words};

/// The fewest letters or digits in the text of a search by value (DIS-9.4a).
const MIN_VALUE_CHARACTERS: usize = 2;

/// The limits of a searched text and of a page of matches (DIS-4.5).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SearchLimits {
    /// The characters of the text, `search_max_chars`.
    pub characters: usize,
    /// Its different words.
    pub words: usize,
    /// The matches of a page, `search_page_size`.
    pub page: usize,
}

impl SearchLimits {
    /// The limits that `settings` configures (DIS-1.9), and the ten words of every search.
    #[must_use]
    pub fn of(settings: &DiscoverSettings) -> Self {
        let size = |setting| usize::try_from(setting).unwrap_or(usize::MAX);
        Self {
            characters: size(settings.search_max_chars),
            words: 10,
            page: size(settings.search_page_size),
        }
    }
}

impl Default for SearchLimits {
    fn default() -> Self {
        Self::of(&DiscoverSettings::default())
    }
}

/// The different words of `text`, the text of a search of the catalog, in the order of their
/// code points.
///
/// # Errors
///
/// `ACC_DIS_SEARCH_TOO_LONG` when it is beyond `limits`, and `ACC_DIS_REQUEST_INVALID` on
/// `/text` when it has no word.
pub(crate) fn searched_words(
    text: &str,
    limits: SearchLimits,
) -> Result<Vec<String>, DiscoverRejection> {
    let folded = folded_within(text, limits)?;
    let different: BTreeSet<_> = words(&folded).collect();
    if different.is_empty() {
        return Err(DiscoverRejection::on("text"));
    }
    Ok(different.into_iter().map(str::to_owned).collect())
}

/// The text of a search by value, which a value must contain, spaces included (DIS-9.4b).
#[derive(Clone, PartialEq, Eq)]
pub struct ValueText(String);

impl ValueText {
    /// The text `text`, within `limits`.
    ///
    /// # Errors
    ///
    /// `ACC_DIS_SEARCH_TOO_LONG` when it is beyond `limits`, and `ACC_DIS_REQUEST_INVALID` on
    /// `/text` when it has fewer than 2 letters or digits.
    pub fn new(text: &str, limits: SearchLimits) -> Result<Self, DiscoverRejection> {
        let folded = folded_within(text, limits)?;
        let counted = folded
            .chars()
            .filter(|character| character.is_alphanumeric());
        if counted.count() < MIN_VALUE_CHARACTERS {
            return Err(DiscoverRejection::on("text"));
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
fn folded_within(text: &str, limits: SearchLimits) -> Result<String, DiscoverRejection> {
    if text.chars().nth(limits.characters).is_some() {
        return Err(DiscoverRejection::SearchTooLong);
    }
    let folded = folded(text);
    let different: BTreeSet<_> = words(&folded).collect();
    if different.len() > limits.words {
        return Err(DiscoverRejection::SearchTooLong);
    }
    Ok(folded)
}

/// The searched text may be personal data, so it is not shown (DIS-4.6).
impl fmt::Debug for ValueText {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("ValueText(..)")
    }
}
