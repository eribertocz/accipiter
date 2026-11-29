//! Dotted paths of claims, such as `realm_access.roles` (IDN-7.1).

use serde_json::{Map, Value};

/// A path of claim names separated by dots.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ClaimPath {
    segments: Vec<String>,
}

impl ClaimPath {
    /// Reads a dotted path: the claim names between the dots.
    #[must_use]
    pub fn new(text: &str) -> Self {
        Self {
            segments: text.split('.').map(str::to_owned).collect(),
        }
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
        let nested = ClaimPath::new("realm_access.roles");
        assert_eq!(nested.find(claims), Some(&json!(["a"])));
        assert_eq!(ClaimPath::new("groups").find(claims), Some(&json!(["b"])));
        assert_eq!(ClaimPath::new("groups.x").find(claims), None);
        assert_eq!(ClaimPath::new("missing").find(claims), None);
        assert_eq!(ClaimPath::new("realm_access..roles").find(claims), None);
    }
}
