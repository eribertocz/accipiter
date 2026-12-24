//! The different words of a catalog, and how a searched word matches each of them (DIS-4.2a).
//!
//! The words are in the order of their code points, so that each begins as much as possible like
//! the one before it. A searched word is compared with all of them in one pass, which reads the
//! beginning that a word shares with the one before it only once.

use super::matching::Class;

/// The fewest characters of a searched word that another may contain.
const MIN_CONTAINED: usize = 3;
/// The most changes that make a typo of any word.
const MAX_CHANGES: usize = 2;
/// The cells of a [`Row`]: the lengths that differ in at most [`MAX_CHANGES`], either way.
const WIDTH: usize = 2 * MAX_CHANGES + 1;
/// More changes than any typo has.
const FAR: u8 = 3;

/// The changes that make the beginning of a word, of some length, of each beginning of the
/// searched word whose length differs in at most [`MAX_CHANGES`], from the shortest to the
/// longest; [`FAR`] when they are more than those of a typo. It is a row of the table of the
/// optimal string alignment distance, where each insertion, deletion, substitution and
/// transposition of two neighbours costs one, and no part of the text is changed twice. The
/// cells left out are always [`FAR`], because each change moves the length by one at most.
type Row = [u8; WIDTH];

/// The different words of a catalog.
#[derive(Default)]
pub(super) struct Vocabulary(Vec<Word>);

/// A word, and how much of its beginning is that of the word before it.
struct Word {
    text: String,
    shared_characters: usize,
    shared_bytes: usize,
}

impl Vocabulary {
    /// The words `words`, which are different and in the order of their code points.
    pub(super) fn new(words: impl IntoIterator<Item = String>) -> Self {
        let mut vocabulary: Vec<Word> = Vec::new();
        for text in words {
            let previous = vocabulary.last().map_or("", |word| word.text.as_str());
            let both = previous.chars().zip(text.chars());
            let shared = both.take_while(|(one, other)| one == other);
            let (mut shared_characters, mut shared_bytes) = (0, 0);
            for (character, _) in shared {
                shared_characters += 1;
                shared_bytes += character.len_utf8();
            }
            vocabulary.push(Word {
                text,
                shared_characters,
                shared_bytes,
            });
        }
        Self(vocabulary)
    }

    /// The class in which `searched` matches each word, in their order. `steps` grows by one for
    /// each word classed and for each of its characters read.
    pub(super) fn classes(&self, searched: &str, steps: &mut u64) -> Vec<Option<Class>> {
        let searched = SearchedWord::new(searched);
        // What is known after each character of the word being read, from none.
        let mut read = vec![searched.nothing_read()];
        let classes = self.0.iter().map(|word| {
            *steps += 1;
            read.truncate(word.shared_characters + 1);
            let own = word.text.get(word.shared_bytes..).unwrap_or_default();
            for character in own.chars() {
                *steps += 1;
                let next = searched.after(&read, character);
                read.push(next);
            }
            searched.class(&read)
        });
        classes.collect()
    }
}

/// What is known of a word once some of its characters are read.
#[derive(Clone, Copy)]
struct Read {
    /// The last character read.
    character: char,
    /// The longest beginning of the searched word that ends here.
    ends: usize,
    /// Whether the whole searched word was found, here or before.
    contained: bool,
    /// Whether the word starts with the searched one.
    starts: bool,
    changes: Row,
}

/// A searched word.
struct SearchedWord {
    characters: Vec<char>,
    /// For each beginning of the word, its longest end that is also a beginning of it, but
    /// itself: from where a search that fails goes on (Knuth, Morris and Pratt).
    borders: Vec<usize>,
    /// The most changes that make a typo of it.
    tolerated: u8,
}

impl SearchedWord {
    fn new(text: &str) -> Self {
        let characters: Vec<char> = text.chars().collect();
        let tolerated = match characters.len() {
            0..=3 => 0,
            4..=7 => 1,
            _ => 2,
        };
        let mut word = Self {
            characters,
            borders: Vec::new(),
            tolerated,
        };
        for (position, character) in word.characters.clone().into_iter().enumerate() {
            let previous = word.borders.last().copied().unwrap_or(0);
            let border = if position == 0 {
                0
            } else {
                word.longest_end(previous, character)
            };
            word.borders.push(border);
        }
        word
    }

    /// The longest beginning of the word that ends with `character`, after the one of `ends`
    /// characters.
    fn longest_end(&self, mut ends: usize, character: char) -> usize {
        loop {
            if self.characters.get(ends) == Some(&character) {
                return ends + 1;
            }
            let Some(shorter) = ends.checked_sub(1).and_then(|last| self.borders.get(last)) else {
                return 0;
            };
            ends = *shorter;
        }
    }

    /// What is known before any character is read: nothing is made of a beginning but by
    /// inserting it.
    fn nothing_read(&self) -> Read {
        let changes = if self.tolerated == 0 {
            [FAR; WIDTH]
        } else {
            [FAR, FAR, 0, 1, 2]
        };
        Read {
            character: '\0',
            ends: 0,
            contained: false,
            starts: false,
            changes,
        }
    }

    /// What is known once `character` is read after `read`.
    fn after(&self, read: &[Read], character: char) -> Read {
        let last = read.last().copied();
        let last = last.unwrap_or_else(|| self.nothing_read());
        let ends = self.longest_end(last.ends, character);
        let whole = ends == self.characters.len();
        Read {
            character,
            ends,
            contained: last.contained || whole,
            starts: last.starts || whole && read.len() == ends,
            changes: self.changes_after(read, &last, character),
        }
    }

    /// The row of the word once `character` is read after `read`, whose last is `last`.
    fn changes_after(&self, read: &[Read], last: &Read, character: char) -> Row {
        let length = read.len();
        let before = length.checked_sub(2).and_then(|place| read.get(place));
        let before = before.map_or([FAR; WIDTH], |read| read.changes);
        let mut row = [FAR; WIDTH];
        // Every change starts from one of these two rows.
        if last.changes == row && before == row {
            return row;
        }
        let mut shorter = FAR;
        let longer = last.changes.iter().skip(1).chain(&[FAR]);
        let cells = last.changes.iter().zip(longer).zip(&before);
        for (offset, (cell, ((same, longer), swapped))) in row.iter_mut().zip(cells).enumerate() {
            // The length of the beginning of the searched word that the cell is for.
            let Some(own) = (length + offset).checked_sub(MAX_CHANGES) else {
                continue;
            };
            let changes = if own == 0 {
                u8::try_from(length).unwrap_or(FAR)
            } else if let Some(searched) = self.characters.get(own - 1) {
                let changed = same + u8::from(*searched != character);
                let one_more = shorter.min(*longer) + 1;
                let second = own
                    .checked_sub(2)
                    .and_then(|place| self.characters.get(place));
                let is_swap = second == Some(&character) && *searched == last.character;
                let swap = if is_swap { swapped + 1 } else { FAR };
                changed.min(one_more).min(swap)
            } else {
                FAR
            };
            *cell = changes.min(FAR);
            shorter = *cell;
        }
        row
    }

    /// The class in which the word matches the one whose characters are all in `read`.
    fn class(&self, read: &[Read]) -> Option<Class> {
        let (last, length) = (read.last()?, read.len() - 1);
        let own = self.characters.len();
        if last.starts {
            let equal = length == own;
            return Some(if equal { Class::Equal } else { Class::Start });
        }
        if last.contained && own >= MIN_CONTAINED {
            return Some(Class::Contained);
        }
        let place = (own + MAX_CHANGES).checked_sub(length)?;
        let changes = last.changes.get(place)?;
        (*changes <= self.tolerated && self.tolerated > 0).then_some(Class::Typo)
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    use super::*;

    /// The distance by its definition, over the whole table.
    fn distance(one: &[char], other: &[char]) -> usize {
        let mut table = vec![vec![0; other.len() + 1]; one.len() + 1];
        for i in 0..=one.len() {
            for j in 0..=other.len() {
                table[i][j] = if i == 0 || j == 0 {
                    i + j
                } else {
                    let changed = usize::from(one[i - 1] != other[j - 1]);
                    let mut cost = (table[i - 1][j - 1] + changed)
                        .min(table[i - 1][j] + 1)
                        .min(table[i][j - 1] + 1);
                    if i > 1 && j > 1 && one[i - 1] == other[j - 2] && one[i - 2] == other[j - 1] {
                        cost = cost.min(table[i - 2][j - 2] + 1);
                    }
                    cost
                };
            }
        }
        table[one.len()][other.len()]
    }

    /// Every word of at most `length` characters of `abc`.
    fn every_word(length: usize) -> Vec<String> {
        let mut words = vec![String::new()];
        let mut from = 0;
        for _ in 0..length {
            let longest = words[from..].to_vec();
            from = words.len();
            for word in longest {
                words.extend(['a', 'b', 'c'].map(|letter| format!("{word}{letter}")));
            }
        }
        words
    }

    /// The class by its definition.
    fn defined(searched: &str, word: &str) -> Option<Class> {
        let (one, other): (Vec<char>, Vec<char>) =
            (searched.chars().collect(), word.chars().collect());
        let tolerated = match one.len() {
            0..=3 => 0,
            4..=7 => 1,
            _ => 2,
        };
        if one == other {
            Some(Class::Equal)
        } else if word.starts_with(searched) {
            Some(Class::Start)
        } else if one.len() >= 3 && word.contains(searched) {
            Some(Class::Contained)
        } else {
            (distance(&one, &other) <= tolerated).then_some(Class::Typo)
        }
    }

    fn assert_as_defined(searched: &BTreeSet<String>, words: &BTreeSet<String>) {
        let vocabulary = Vocabulary::new(words.iter().cloned());
        for searched in searched {
            let classes = vocabulary.classes(searched, &mut 0);
            assert_eq!(classes.len(), words.len());
            for (word, class) in words.iter().zip(classes) {
                assert_eq!(class, defined(searched, word), "{searched} {word}");
            }
        }
    }

    #[test]
    fn dis_4_2a_every_word_matches_as_the_definition_of_the_classes_says() {
        let words: BTreeSet<String> = every_word(6)
            .into_iter()
            .filter(|word| !word.is_empty())
            .collect();
        let searched = every_word(5)
            .into_iter()
            .filter(|word| !word.is_empty())
            .collect();
        assert_as_defined(&searched, &words);
    }

    #[test]
    fn dis_4_2a_two_changes_of_a_long_word_match_as_the_definition_says() {
        let words = ["abcabcab", "ñandúes0", "aaaaaaaa", "abababab"];
        let changed = |word: &str| -> BTreeSet<String> {
            let characters: Vec<char> = word.chars().collect();
            let mut changed = BTreeSet::new();
            for place in 0..=characters.len() {
                let (start, end) = characters.split_at(place);
                let joined = |middle: &[char], end: &[char]| {
                    [start, middle, end].concat().into_iter().collect()
                };
                changed.insert(joined(&['b'], end));
                if let [first, rest @ ..] = end {
                    changed.insert(joined(&[], rest));
                    changed.insert(joined(&['ñ'], rest));
                    if let [second, rest @ ..] = rest {
                        changed.insert(joined(&[*second, *first], rest));
                    }
                }
            }
            changed
        };
        for word in words {
            let once = changed(word);
            let twice: BTreeSet<String> = once.iter().flat_map(|word| changed(word)).collect();
            let thrice: BTreeSet<String> = twice
                .iter()
                .step_by(7)
                .flat_map(|word| changed(word))
                .collect();
            let every = once.into_iter().chain(twice).chain(thrice).collect();
            assert_as_defined(&BTreeSet::from([word.to_owned()]), &every);
        }
    }

    #[test]
    fn dis_4_2a_no_part_of_a_word_is_changed_twice() {
        // The unrestricted distance is 2: a swap, then a letter inside it.
        let words = Vocabulary::new(["abcdefgh".to_owned()]);
        assert_eq!(words.classes("cadefgh", &mut 0), [None]);
    }
}
