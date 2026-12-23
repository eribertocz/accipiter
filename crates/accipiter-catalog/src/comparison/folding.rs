//! The text as it is compared, and its words (DIS-4.2a).

use unicode_normalization::char::{decompose_compatible, is_combining_mark};

/// `text` after the normalization NFKD, without its combining marks, with each character in its
/// full upper case, and that in its full lower case: `Facturación` is `facturacion`, `Straße` is
/// `strasse`, and the two lower-case sigmas are one. The mapping of a single character does not
/// depend on its neighbours nor on a language.
///
/// Each character is decomposed alone: all that NFKD does between neighbours is to order their
/// combining marks, which are left out.
pub(super) fn folded(text: &str) -> String {
    let mut folded = String::with_capacity(text.len());
    for character in text.chars() {
        if character.is_ascii() {
            // The same, sooner: it is most of the text of a catalog.
            folded.push(character.to_ascii_lowercase());
            continue;
        }
        decompose_compatible(character, |part| {
            if !is_combining_mark(part) {
                folded.extend(part.to_uppercase().flat_map(char::to_lowercase));
            }
        });
    }
    folded
}

/// The words of `folded`: what is between the characters that are neither letters nor digits.
pub(super) fn words(folded: &str) -> impl Iterator<Item = &str> {
    folded
        .split(|character: char| !character.is_alphanumeric())
        .filter(|word| !word.is_empty())
}
