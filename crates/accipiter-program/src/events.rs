//! The event sink of 0.2.0: one line on standard error per identity rejection or event
//! (IDN-11.9).

use std::io::Write as _;

use accipiter_core::{EventSink, IdentityRecord};

/// Writes every identity record to standard error, before the audit log exists (IDN-11.9).
#[derive(Debug, Default)]
pub struct StandardErrorSink;

/// The line of `record`: `<code> issuer=<issuer_id or -> request_id=<request_id>`, and nothing
/// else (IDN-11.9). No claim value or token can appear: [`IdentityRecord`] holds only a code of
/// the registry, an issuer identifier and a request identifier.
pub fn line(record: &IdentityRecord) -> String {
    let issuer = record
        .issuer_id
        .as_ref()
        .map_or("-", |issuer| issuer.as_str());
    format!(
        "{} issuer={issuer} request_id={}\n",
        record.code, record.request_id
    )
}

impl EventSink for StandardErrorSink {
    fn record(&self, record: &IdentityRecord) {
        let mut output = std::io::stderr().lock();
        let _ = output
            .write_all(line(record).as_bytes())
            .and_then(|()| output.flush());
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use accipiter_core::{IssuerId, RequestId};

    fn request_id() -> RequestId {
        RequestId::parse("01890a5d-ac96-774b-bcce-b302099a8057").unwrap()
    }

    #[test]
    fn idn_11_9_a_rejected_token_is_one_line_without_issuer() {
        let record = IdentityRecord {
            code: "ACC_IDN_SIGNATURE_INVALID",
            issuer_id: None,
            request_id: request_id(),
        };
        assert_eq!(
            line(&record),
            "ACC_IDN_SIGNATURE_INVALID issuer=- request_id=01890a5d-ac96-774b-bcce-b302099a8057\n"
        );
    }

    #[test]
    fn idn_11_9_an_identity_event_names_its_issuer_and_holds_no_claim_value() {
        let record = IdentityRecord {
            code: "ACC_IDN_SCOPE_ABOVE_CEILING",
            issuer_id: Some(IssuerId::new("company".to_owned()).unwrap()),
            request_id: request_id(),
        };
        let text = line(&record);
        assert_eq!(
            text,
            "ACC_IDN_SCOPE_ABOVE_CEILING issuer=company request_id=01890a5d-ac96-774b-bcce-b302099a8057\n"
        );
        let words: Vec<&str> = text.split_whitespace().collect();
        assert_eq!(words.len(), 3);
        assert!(!text.contains("eyJ") && !text.contains("scope="));
    }
}
