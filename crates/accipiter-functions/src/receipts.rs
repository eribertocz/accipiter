//! Reading the input of the verification of a receipt and of the comparison of two requests, and
//! writing what a verification found (RCP-6.2a, RCP-6.7a).

use accipiter_core::{Comparison, ReceiptVerdict};
use serde_json::{Value, json};

/// The receipt of a body that is exactly the object `{"receipt": <string>}`; `None` for any
/// other body, which answers `ACC_RCP_MALFORMED` (RCP-6.2a).
#[must_use]
pub fn read_receipt(body: &[u8]) -> Option<String> {
    let Value::Object(mut members) = serde_json::from_slice(body).ok()? else {
        return None;
    };
    match (members.len(), members.remove("receipt")) {
        (1, Some(Value::String(receipt))) => Some(receipt),
        _ => None,
    }
}

/// The document of `verdict`, the answer object of RCP-6.2a. A receipt that is not valid has every member `null` but
/// `valid` and `reason`.
#[must_use]
pub fn verdict_value(verdict: &ReceiptVerdict) -> Value {
    match verdict {
        ReceiptVerdict::Invalid(reason) => json!({
            "valid": false,
            "reason": reason.name(),
            "receipt_id": null,
            "key": null,
            "trustworthy": null,
            "notices": null,
        }),
        ReceiptVerdict::Valid {
            receipt_id,
            kid,
            in_force,
            notices,
        } => json!({
            "valid": true,
            "reason": null,
            "receipt_id": receipt_id,
            "key": { "kid": kid, "in_force": in_force },
            "trustworthy": verdict.is_trustworthy(),
            "notices": notices.iter().map(|notice| notice.name()).collect::<Vec<_>>(),
        }),
    }
}

/// The comparison of a body that is exactly `{"first": <string>, "second": <string>}`; `None`
/// for any other body, which answers `ACC_RCP_MALFORMED` (RCP-6.7a).
#[must_use]
pub fn read_comparison(body: &[u8]) -> Option<Comparison> {
    let Value::Object(mut members) = serde_json::from_slice(body).ok()? else {
        return None;
    };
    match (
        members.len(),
        members.remove("first"),
        members.remove("second"),
    ) {
        (2, Some(Value::String(first)), Some(Value::String(second))) => {
            Some(Comparison { first, second })
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use accipiter_core::{InvalidReceipt, VerifyNotice};

    use super::*;

    #[test]
    fn rcp_6_2a_only_the_object_with_one_string_receipt_is_read() {
        assert_eq!(
            read_receipt(br#"{"receipt":"a.b.c"}"#).as_deref(),
            Some("a.b.c")
        );
        for body in [
            &b""[..],
            b"{}",
            b"[]",
            br#"{"receipt":1}"#,
            br#"{"receipt":"a.b.c","other":1}"#,
            br#""a.b.c""#,
        ] {
            assert_eq!(read_receipt(body), None);
        }
    }

    #[test]
    fn rcp_6_2a_an_invalid_receipt_answers_its_reason_and_nulls() {
        assert_eq!(
            verdict_value(&ReceiptVerdict::Invalid(InvalidReceipt::UnknownKey)),
            json!({
                "valid": false,
                "reason": "unknown_key",
                "receipt_id": null,
                "key": null,
                "trustworthy": null,
                "notices": null,
            })
        );
    }

    #[test]
    fn rcp_6_2a_a_valid_receipt_answers_its_key_and_notices() {
        let verdict = ReceiptVerdict::Valid {
            receipt_id: "r-1".to_owned(),
            kid: "k-1".to_owned(),
            in_force: false,
            notices: vec![VerifyNotice::RepeatUnavailable],
        };
        assert_eq!(
            verdict_value(&verdict),
            json!({
                "valid": true,
                "reason": null,
                "receipt_id": "r-1",
                "key": { "kid": "k-1", "in_force": false },
                "trustworthy": false,
                "notices": ["repeat_unavailable"],
            })
        );
    }
    #[test]
    fn rcp_6_7a_only_the_object_of_two_strings_is_read() {
        assert_eq!(
            read_comparison(br#"{"first":"a","second":"b"}"#),
            Some(Comparison {
                first: "a".to_owned(),
                second: "b".to_owned(),
            })
        );
        for body in [
            &b""[..],
            b"{}",
            b"[]",
            br#"{"first":"a"}"#,
            br#"{"first":"a","second":1}"#,
            br#"{"first":"a","second":"b","third":"c"}"#,
            br#"{"first":"a","other":"b"}"#,
        ] {
            assert_eq!(read_comparison(body), None);
        }
    }
}
