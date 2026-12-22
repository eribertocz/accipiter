//! The event sink of 0.2.0: one line on standard error per identity rejection or event
//! (IDN-11.9), in the form every line of `serve` has (ADM-10.4).

use std::io::Write as _;
use std::sync::Arc;

use accipiter_core::{Clock, EventSink, IdentityRecord};

use crate::process_log::{LineLevel, common_members, quoted};

/// Writes every identity record to standard error, with the time of the injected clock.
pub struct StandardErrorSink {
    clock: Arc<dyn Clock>,
}

impl StandardErrorSink {
    /// A sink whose lines have the time of `clock`.
    pub fn new(clock: Arc<dyn Clock>) -> Self {
        Self { clock }
    }
}

/// The line of `record` written at `unix_nanoseconds`: the code as `message`, `issuer` (`-` when
/// it is not reported), `request_id`, and nothing else (IDN-11.9, ADM-10.4). No claim value or
/// token can appear: [`IdentityRecord`] holds only a code of the registry, an issuer identifier
/// and a request identifier.
pub fn line(record: &IdentityRecord, unix_nanoseconds: i128) -> String {
    let issuer = record
        .issuer_id
        .as_ref()
        .map_or("-", |issuer| issuer.as_str());
    format!(
        "{{{},\"issuer\":{},\"request_id\":{}}}\n",
        common_members(unix_nanoseconds, LineLevel::Error, record.code),
        quoted(issuer),
        quoted(&record.request_id.to_string()),
    )
}

impl EventSink for StandardErrorSink {
    fn record(&self, record: &IdentityRecord) {
        let text = line(record, self.clock.now_utc().unix_nanoseconds());
        let mut output = std::io::stderr().lock();
        let _ = output
            .write_all(text.as_bytes())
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
            line(&record, 0),
            concat!(
                r#"{"timestamp":"1970-01-01T00:00:00.000000000Z","level":"error","#,
                r#""message":"ACC_IDN_SIGNATURE_INVALID","issuer":"-","#,
                r#""request_id":"01890a5d-ac96-774b-bcce-b302099a8057"}"#,
                "\n"
            )
        );
    }

    #[test]
    fn idn_11_9_an_identity_event_names_its_issuer_and_holds_no_claim_value() {
        let record = IdentityRecord {
            code: "ACC_IDN_SCOPE_ABOVE_CEILING",
            issuer_id: Some(IssuerId::new("company".to_owned()).unwrap()),
            request_id: request_id(),
        };
        let text = line(&record, 0);
        let object: serde_json::Value = serde_json::from_str(&text).unwrap();
        assert_eq!(object["message"], "ACC_IDN_SCOPE_ABOVE_CEILING");
        assert_eq!(object["issuer"], "company");
        assert_eq!(object.as_object().unwrap().len(), 5);
        assert!(!text.contains("eyJ") && !text.contains("scope="));
    }
}
