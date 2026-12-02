//! The key of an object inside a place: a relative path that cannot leave it (OPS-2.7).

use std::fmt;

use object_store::path::Path;

/// The key of an object, relative to the root of its place.
///
/// It is one or more segments separated by `/`. No segment is empty, `.` or `..`, and no
/// character is a `\` or a control character, so a key never names anything outside its place
/// (OPS-2.7).
#[derive(Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct ObjectKey(Path);

impl ObjectKey {
    /// The key `text`, or `None` when it is not a key.
    #[must_use]
    pub fn new(text: &str) -> Option<Self> {
        let segments_valid = text
            .split('/')
            .all(|segment| !segment.is_empty() && segment != "." && segment != "..");
        let characters_valid = !text
            .chars()
            .any(|character| character == '\\' || character.is_control());
        if !segments_valid || !characters_valid {
            return None;
        }
        let path = Path::parse(text).ok()?;
        (path.as_ref() == text).then_some(Self(path))
    }

    /// The key as text.
    #[must_use]
    pub fn as_str(&self) -> &str {
        self.0.as_ref()
    }

    pub(super) fn path(&self) -> &Path {
        &self.0
    }

    pub(super) fn from_path(path: &Path) -> Option<Self> {
        Self::new(path.as_ref())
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
            "a\\..\\b",
            "a/",
            "line\nbreak",
        ] {
            assert_eq!(ObjectKey::new(text), None, "{text:?}");
        }
        assert_eq!(
            ObjectKey::new("audit/2026/11/1").unwrap().as_str(),
            "audit/2026/11/1"
        );
    }
}
