//! The references of a wide-table request, read by the rules of names of Menura (E1-3.1, E0D-1),
//! so that each one is found in `describe`, which writes normalized names (RCP-2.6a, AUD-3.1b).

/// The double quote that delimits an identifier.
const QUOTE: char = '"';

/// The normalized parts of `reference`, split at each `.` outside a delimited identifier
/// (E1-3.1); `None` when a part is a malformed delimited identifier (E0D-1.4).
pub(super) fn normalized_parts(reference: &str) -> Option<Vec<String>> {
    let mut inside_quotes = false;
    reference
        .split(|character| {
            inside_quotes ^= character == QUOTE;
            character == '.' && !inside_quotes
        })
        .map(normalized_part)
        .collect()
}

/// One part, normalized: the content of a delimited identifier, else its upper case (E0D-1.1).
fn normalized_part(part: &str) -> Option<String> {
    if !part.starts_with(QUOTE) {
        return Some(part.chars().map(upper_case).collect());
    }
    let inner = part.strip_prefix(QUOTE)?.strip_suffix(QUOTE)?;
    let without_pairs = inner.replace("\"\"", "");
    if inner.is_empty() || without_pairs.contains(QUOTE) {
        return None;
    }
    Some(inner.replace("\"\"", "\""))
}

/// The Unicode simple upper-case mapping of `character`, which Menura normalizes with: one
/// character for each character. Where the full mapping has several characters, the simple one
/// is the character itself, except for the Greek letters with a small iota subscript.
fn upper_case(character: char) -> char {
    let mut full = character.to_uppercase();
    if let (Some(single), None) = (full.next(), full.next()) {
        return single;
    }
    let code = u32::from(character);
    let upper = match code {
        0x1F80..=0x1F87 | 0x1F90..=0x1F97 | 0x1FA0..=0x1FA7 => code + 8,
        0x1FB3 | 0x1FC3 | 0x1FF3 => code + 9,
        _ => code,
    };
    char::from_u32(upper).unwrap_or(character)
}

#[cfg(test)]
mod tests {
    use super::normalized_parts;

    /// The parts of a well-formed reference, joined by `|`.
    fn parts(reference: &str) -> String {
        normalized_parts(reference).unwrap().join("|")
    }

    #[test]
    fn rcp_2_6a_a_regular_name_is_upper_case_and_a_delimited_one_is_exact() {
        assert_eq!(parts("orders.Status"), "ORDERS|STATUS");
        assert_eq!(parts("orders.\"Net.Amount\""), "ORDERS|Net.Amount");
        assert_eq!(parts("\"a\"\"b\""), "a\"b");
        for malformed in ["\"", "\"\"", "\"a", "\"a\"b\"", "orders.\"a\"\""] {
            assert_eq!(normalized_parts(malformed), None, "{malformed}");
        }
    }

    #[test]
    fn rcp_2_6a_upper_case_is_the_simple_mapping_of_menura() {
        assert_eq!(parts("stra\u{df}e"), "STRA\u{df}E");
        assert_eq!(parts("r\u{e9}gion"), "R\u{c9}GION");
        assert_eq!(parts("\u{1f80}"), "\u{1f88}");
        assert_eq!(parts("\u{1fb3}"), "\u{1fbc}");
        assert_eq!(parts("\u{1fb2}"), "\u{1fb2}");
    }
}
