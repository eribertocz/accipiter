//! The comparison of the two searches (DIS-4.2 to DIS-4.3, DIS-9.4b): how a text is folded and
//! split into words, how well an element matches, and the order of the matches.
//!
//! Everything here is a pure function of its arguments and compares numbers and code points, so
//! the same catalog, text and usage give the same matches in the same order on every platform.

mod element;
mod folding;
mod matching;
mod order;
mod text;
mod vocabulary;

pub(crate) use element::{GatheredTexts, SearchedCatalog};
pub(crate) use order::{Match, search};
pub(crate) use text::searched_words;
pub use text::{SearchLimits, ValueText};

#[cfg(test)]
mod tests;
