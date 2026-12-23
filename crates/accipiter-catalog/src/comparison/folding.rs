//! The text as it is compared, and its words (DIS-4.2a).

/// `text` with each character in its full upper case, and that in its full lower case: `Straße`
/// is `strasse`, and the two lower-case sigmas are one. The mapping of a single character does
/// not depend on its neighbours nor on a language.
pub(super) fn folded(text: &str) -> String {
    if text.is_ascii() {
        // The same, sooner: it is most of the text of a catalog.
        return text.to_ascii_lowercase();
    }
    text.chars()
        .flat_map(char::to_uppercase)
        .flat_map(char::to_lowercase)
        .collect()
}

/// The words of `folded`: what is between the characters that are neither letters nor digits.
pub(super) fn words(folded: &str) -> impl Iterator<Item = &str> {
    folded
        .split(|character: char| !character.is_alphanumeric())
        .filter(|word| !word.is_empty())
}
