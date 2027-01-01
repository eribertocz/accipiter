//! The audit records of a step against what it expects (CFS-3.6).

use serde_json::Value;

use crate::case::Audit;

/// How `records`, those of the request of a step, differ from `expected`.
#[must_use]
pub fn differences(expected: &Audit, records: &[Value]) -> Vec<String> {
    let mut found = Vec::new();
    if u64::try_from(records.len()).ok() != Some(expected.records) {
        let (number, expected) = (records.len(), expected.records);
        found.push(format!("audit: {number} records instead of {expected}"));
    }
    if let Some(purpose) = &expected.purpose {
        let others = records.iter().map(|record| text(record, "/purpose"));
        for other in others.filter(|other| other != purpose) {
            found.push(format!("audit: the purpose {other} instead of {purpose}"));
        }
    }
    if let (Some(outcome), Some(last)) = (&expected.outcome, records.last()) {
        let other = outcome_of(last);
        if other != *outcome {
            found.push(format!("audit: the outcome {other} instead of {outcome}"));
        }
    }
    found
}

/// The outcome of `record`: its error code, or its status when it has none.
fn outcome_of(record: &Value) -> String {
    let code = record.pointer("/outcome/code").and_then(Value::as_str);
    code.map_or_else(|| text(record, "/outcome/status"), str::to_owned)
}

/// The text at `place` of `record`, `none` when there is none.
fn text(record: &Value, place: &str) -> String {
    let found = record.pointer(place).and_then(Value::as_str);
    found.unwrap_or("none").to_owned()
}

/// Which of `forbidden`, each with what it is, `records` hold (AUD-1.4).
#[must_use]
pub fn held(records: &[Value], forbidden: &[(String, &'static str)]) -> Vec<String> {
    let texts: Vec<String> = records.iter().map(Value::to_string).collect();
    let mut found: Vec<&str> = forbidden
        .iter()
        .filter(|(text, _)| !text.is_empty() && texts.iter().any(|record| record.contains(text)))
        .map(|(_, what)| *what)
        .collect();
    found.dedup();
    let held = found.into_iter();
    held.map(|what| format!("audit: a record holds {what}"))
        .collect()
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    /// No difference.
    const NONE: [&str; 0] = [];

    #[test]
    fn cfs_3_6_the_number_the_purpose_and_the_outcome_are_checked() {
        let end = json!({"purpose": "query", "outcome": {"status": "error", "code": "CODE_X"}});
        let records = [json!({"purpose": "query", "phase": "start"}), end];
        let expected = |records, purpose: &str, outcome: &str| Audit {
            records,
            purpose: Some(purpose.to_owned()),
            outcome: Some(outcome.to_owned()),
        };
        assert_eq!(differences(&expected(2, "query", "CODE_X"), &records), NONE);
        let all = differences(&expected(1, "query", "ok"), &records);
        let found = [
            "audit: 2 records instead of 1",
            "audit: the outcome CODE_X instead of ok",
        ];
        assert_eq!(all, found);
        assert_eq!(
            differences(&expected(2, "discover", "CODE_X"), &records).len(),
            2
        );
        let ok = [json!({"purpose": "query", "outcome": {"status": "ok"}})];
        assert_eq!(differences(&expected(1, "query", "ok"), &ok), NONE);
    }

    #[test]
    fn cfs_3_6_a_record_that_holds_what_it_must_not_is_found_without_its_text() {
        let forbidden = [
            ("SECRET".to_owned(), "a secret"),
            ("TOKEN".to_owned(), "the access token"),
        ];
        let records = [json!({"asked": {"sql": "x TOKEN y"}})];
        let found = ["audit: a record holds the access token"];
        assert_eq!(held(&records, &forbidden), found);
        assert_eq!(held(&[json!({"a": 1})], &forbidden), NONE);
    }
}
