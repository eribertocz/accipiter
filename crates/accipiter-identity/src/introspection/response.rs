//! The introspection response: a JSON object with a boolean `active` (RFC 7662, section 2.2).

use serde_json::Value;

/// The `active` member of `body`; `None` when `body` is not a JSON object with a boolean
/// `active`, which counts as no answer (IDN-9.5).
pub(crate) fn active(body: &[u8]) -> Option<bool> {
    match serde_json::from_slice::<Value>(body).ok()? {
        Value::Object(members) => members.get("active").and_then(Value::as_bool),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn idn_9_5_only_an_object_with_a_boolean_active_is_an_answer() {
        assert_eq!(active(br#"{"active": true, "sub": "a"}"#), Some(true));
        assert_eq!(active(br#"{"active": false}"#), Some(false));
        assert_eq!(active(br#"{"active": "true"}"#), None);
        assert_eq!(active(br#"{"sub": "a"}"#), None);
        assert_eq!(active(br"[true]"), None);
        assert_eq!(active(br"true"), None);
        assert_eq!(active(b"not json"), None);
        assert_eq!(active(b""), None);
    }
}
