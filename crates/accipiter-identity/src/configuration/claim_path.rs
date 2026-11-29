//! Dotted paths of claims, such as `realm_access.roles` (IDN-7.1).

use serde_json::{Map, Value};

/// A path of one or more claim names separated by dots.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ClaimPath {
    segments: Vec<String>,
}

impl ClaimPath {
    /// Parses a dotted path. Every segment is non-empty.
    #[must_use]
    pub fn parse(text: &str) -> Option<Self> {
        let segments: Vec<String> = text.split('.').map(str::to_owned).collect();
        if segments.iter().any(String::is_empty) {
            return None;
        }
        Some(Self { segments })
    }

    /// Returns the value at this path in `claims`, or `None` when a segment is missing or a
    /// value on the way is not an object.
    #[must_use]
    pub fn find<'a>(&self, claims: &'a Map<String, Value>) -> Option<&'a Value> {
        let (first, rest) = self.segments.split_first()?;
        let mut value = claims.get(first)?;
        for segment in rest {
            value = value.as_object()?.get(segment)?;
        }
        Some(value)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn idn_7_1_a_dotted_path_reaches_nested_claims() {
        let claims = json!({"realm_access": {"roles": ["a"]}, "groups": ["b"]});
        let claims = claims.as_object().unwrap();
        let nested = ClaimPath::parse("realm_access.roles").unwrap();
        assert_eq!(nested.find(claims), Some(&json!(["a"])));
        assert_eq!(
            ClaimPath::parse("groups").unwrap().find(claims),
            Some(&json!(["b"]))
        );
        assert_eq!(ClaimPath::parse("groups.x").unwrap().find(claims), None);
        assert_eq!(ClaimPath::parse("missing").unwrap().find(claims), None);
        assert_eq!(ClaimPath::parse("a..b"), None);
        assert_eq!(ClaimPath::parse(""), None);
    }
}
