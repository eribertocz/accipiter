//! The key of an object inside a place: a relative path that cannot leave it (OPS-2.7).

use std::fmt;

/// The key of an object, relative to the root of its place.
///
/// It is one or more segments separated by `/`. No segment is empty or starts with `.` (so
/// neither `.` nor `..` is one), and no character is a `\` or a control character, so a key
/// never names anything outside its place (OPS-2.7).
#[derive(Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct ObjectKey(String);

impl ObjectKey {
    /// The key `text`, or `None` when it is not a key.
    #[must_use]
    pub fn new(text: &str) -> Option<Self> {
        let segments_valid = text
            .split('/')
            .all(|segment| !segment.is_empty() && !segment.starts_with('.'));
        let characters_valid = !text
            .chars()
            .any(|character| character == '\\' || character.is_control());
        (segments_valid && characters_valid).then(|| Self(text.to_owned()))
    }

    /// The key as text.
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }

    /// Whether the key is `prefix` or lies under it, segment by segment.
    #[must_use]
    pub fn is_under(&self, prefix: &Self) -> bool {
        self.0 == prefix.0
            || self
                .0
                .strip_prefix(prefix.as_str())
                .is_some_and(|rest| rest.starts_with('/'))
    }
}

impl fmt::Debug for ObjectKey {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_tuple("ObjectKey")
            .field(&self.as_str())
            .finish()
    }
}

impl fmt::Display for ObjectKey {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(self.as_str())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ops_2_7_no_key_names_anything_outside_its_place() {
        for text in [
            "",
            "/",
            "/etc/passwd",
            "../outside",
            "a/../../outside",
            "a//b",
            "a/./b",
            ".",
            "..",
            ".hidden",
            "a\\..\\b",
            "a/",
            "line\nbreak",
        ] {
            assert_eq!(ObjectKey::new(text), None, "{text:?}");
        }
        let key = ObjectKey::new("audit/2026/11/1").unwrap();
        assert_eq!(key.as_str(), "audit/2026/11/1");
        assert!(key.is_under(&ObjectKey::new("audit/2026").unwrap()));
        assert!(key.is_under(&key));
        assert!(!key.is_under(&ObjectKey::new("audit/20").unwrap()));
    }
}
