//! The dotted path of a configuration key, as a report writes it (ADM-2.11).

use std::fmt::Write as _;

/// One step of a key path.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Segment {
    /// A key of a table.
    Key(String),
    /// The position of an element in a list, counted from 0.
    Index(usize),
}

/// The path from the root table to a key or to an element of a list.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct KeyPath {
    segments: Vec<Segment>,
}

impl KeyPath {
    /// The path of `key` inside the table at this path.
    pub fn key(&self, key: &str) -> Self {
        self.with(Segment::Key(key.to_owned()))
    }

    /// The path of the element at `index` of the list at this path.
    pub fn index(&self, index: usize) -> Self {
        self.with(Segment::Index(index))
    }

    fn with(&self, segment: Segment) -> Self {
        let mut segments = self.segments.clone();
        segments.push(segment);
        Self { segments }
    }

    /// The text of the path: keys joined by dots, indexes in brackets
    /// (`identity.issuers[0].audience`). A key that is not a bare TOML key is written quoted.
    pub fn text(&self) -> String {
        let mut text = String::new();
        for segment in &self.segments {
            match segment {
                Segment::Key(key) => {
                    if !text.is_empty() {
                        text.push('.');
                    }
                    push_key(&mut text, key);
                }
                Segment::Index(index) => {
                    let _ = write!(text, "[{index}]");
                }
            }
        }
        text
    }
}

fn is_bare(key: &str) -> bool {
    !key.is_empty()
        && key
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || byte == b'_' || byte == b'-')
}

fn push_key(text: &mut String, key: &str) {
    if is_bare(key) {
        text.push_str(key);
        return;
    }
    text.push('"');
    for character in key.chars() {
        match character {
            '"' => text.push_str("\\\""),
            '\\' => text.push_str("\\\\"),
            character if character.is_control() => {
                let _ = write!(text, "\\u{:04X}", u32::from(character));
            }
            character => text.push(character),
        }
    }
    text.push('"');
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn adm_2_11_keys_are_dotted_and_indexes_bracketed() {
        let path = KeyPath::default()
            .key("identity")
            .key("issuers")
            .index(0)
            .key("audience");
        assert_eq!(path.text(), "identity.issuers[0].audience");
        assert_eq!(KeyPath::default().key("a").index(2).text(), "a[2]");
    }

    #[test]
    fn adm_2_11_keys_that_are_not_bare_are_quoted() {
        let path = KeyPath::default()
            .key("roles_map")
            .key("bi analyst")
            .key("a\"b\n");
        assert_eq!(path.text(), "roles_map.\"bi analyst\".\"a\\\"b\\u000A\"");
        assert_eq!(KeyPath::default().key("").text(), "\"\"");
        assert_eq!(KeyPath::default().key("bi-analyst").text(), "bi-analyst");
    }
}
