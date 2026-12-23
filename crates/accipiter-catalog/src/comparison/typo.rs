//! The typos a search tolerates (DIS-4.2a): the optimal string alignment distance, where each
//! insertion, deletion, substitution and transposition of two neighbours costs one, and no part
//! of the text is changed twice.

use std::str::Chars;

/// The most changes that make a typo of a word of `characters` characters.
pub(super) const fn tolerated(characters: usize) -> usize {
    match characters {
        0..=3 => 0,
        4..=7 => 1,
        _ => 2,
    }
}

/// Whether at most `changes` changes make `other` of `one`.
///
/// Up to the first difference nothing is gained by a change, so only there is each change
/// tried. As the changes are at most two, the time is that of reading the words a few times.
pub(super) fn within(mut one: Chars<'_>, mut other: Chars<'_>, changes: usize) -> bool {
    loop {
        let (from_one, from_other) = (one.clone(), other.clone());
        let (first, second) = match (one.next(), other.next()) {
            (None, None) => return true,
            (Some(first), Some(second)) if first == second => continue,
            differing => differing,
        };
        let Some(left) = changes.checked_sub(1) else {
            return false;
        };
        if first.is_some() && within(one.clone(), from_other, left)
            || second.is_some() && within(from_one, other.clone(), left)
        {
            return true;
        }
        if first.is_none() || second.is_none() {
            return false;
        }
        return within(one.clone(), other.clone(), left)
            || one.next() == second && other.next() == first && within(one, other, left);
    }
}

#[cfg(test)]
mod tests {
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

    #[test]
    fn dis_4_2a_the_distance_is_the_optimal_string_alignment_one() {
        let words = every_word(5);
        let characters: Vec<Vec<char>> = words.iter().map(|word| word.chars().collect()).collect();
        for (one, of_one) in words.iter().zip(&characters) {
            for (other, of_other) in words.iter().zip(&characters) {
                let expected = distance(of_one, of_other);
                for changes in 0..=2 {
                    let within = within(one.chars(), other.chars(), changes);
                    assert_eq!(within, expected <= changes, "{one} {other} {changes}");
                }
            }
        }
    }

    #[test]
    fn dis_4_2a_no_part_of_a_word_is_changed_twice() {
        // The unrestricted distance is 2: a swap, then a letter inside it.
        assert!(!within("ca".chars(), "abc".chars(), 2));
        assert!(within("ca".chars(), "abc".chars(), 3));
    }
}
