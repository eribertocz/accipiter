//! The typos a search tolerates (DIS-4.2a): the optimal string alignment distance, where each
//! insertion, deletion, substitution and transposition of two neighbours costs one, and no part
//! of the text is changed twice.

/// The largest distance at which a word of `characters` characters is a typo of another.
const fn tolerated(characters: usize) -> usize {
    match characters {
        0..=3 => 0,
        4..=7 => 1,
        _ => 2,
    }
}

/// Whether `word` is at a tolerated distance of the word `searched`, from which it differs.
pub(super) fn is_typo(searched: &[char], word: &str) -> bool {
    let limit = tolerated(searched.len());
    // The length alone tells most words apart, and no distance is computed for them.
    limit > 0
        && word.chars().count().abs_diff(searched.len()) <= limit
        && distance(searched, word) <= limit
}

/// The optimal string alignment distance between `one` and `other`.
fn distance(one: &[char], other: &str) -> usize {
    let mut before_previous: Vec<usize> = Vec::new();
    let mut previous: Vec<usize> = (0..=one.len()).collect();
    let mut last = None;
    for (row, character) in other.chars().enumerate() {
        let mut current = Vec::with_capacity(previous.len());
        let mut left = row + 1;
        current.push(left);
        let above = previous.iter().zip(previous.iter().skip(1));
        for (column, (expected, (diagonal, above))) in one.iter().zip(above).enumerate() {
            let changed = diagonal + usize::from(*expected != character);
            let mut cost = changed.min(above + 1).min(left + 1);
            let neighbour = column.checked_sub(1).and_then(|before| one.get(before));
            if neighbour == Some(&character)
                && last == Some(*expected)
                && let Some(swapped) = column
                    .checked_sub(1)
                    .and_then(|before| before_previous.get(before))
            {
                cost = cost.min(swapped + 1);
            }
            current.push(cost);
            left = cost;
        }
        before_previous = std::mem::replace(&mut previous, current);
        last = Some(character);
    }
    previous.last().copied().unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn between(one: &str, other: &str) -> usize {
        distance(&one.chars().collect::<Vec<_>>(), other)
    }

    #[test]
    fn dis_4_2a_the_distance_is_the_optimal_string_alignment_one() {
        for (one, other, expected) in [
            ("energy", "energy", 0),
            ("enrgy", "energy", 1),
            ("energgy", "energy", 1),
            ("enerky", "energy", 1),
            ("eenrg", "energy", 2),
            ("enegry", "energy", 1),
            // Optimal string alignment changes no part twice; the unrestricted distance is 2.
            ("ca", "abc", 3),
            ("колонки", "колнки", 1),
        ] {
            assert_eq!(between(one, other), expected, "{one} {other}");
            assert_eq!(between(other, one), expected, "{other} {one}");
        }
    }

    #[test]
    fn dis_4_2a_the_tolerance_depends_on_the_characters_of_the_searched_word() {
        let typo =
            |searched: &str, word: &str| is_typo(&searched.chars().collect::<Vec<_>>(), word);
        assert!(!typo("zon", "zone"), "3 characters");
        assert!(typo("zome", "zone"), "4 characters");
        assert!(!typo("colecti", "collectio"), "7 characters, distance 2");
        assert!(typo("colectin", "collection"), "8 characters, distance 2");
        assert!(!typo("colectin", "collections"), "distance 3");
    }
}
