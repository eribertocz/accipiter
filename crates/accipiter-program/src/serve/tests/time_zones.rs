//! The list of time zones of `serve`, read from a real worker process at start-up (SES-3.3,
//! EXD-2.5): `POST /v1/sessions` with a time zone compares it byte for byte, and without a worker
//! binary start-up still succeeds and opening answers `ACC_SES_UNAVAILABLE`.

use std::sync::Arc;

use accipiter_session::Publications;
use serde_json::Value;

use super::configuration;
use super::end_to_end::{Replica, post, serving, token};

/// A door in development mode, behind equipment that terminates TLS.
const DEVELOPMENT: &str = "environment = \"development\"\n[identity]\n\
                           resource = \"https://a.test.example\"\ndev_issuer = true\n\
                           [doors.api]\nenabled = true\nlisten = \"127.0.0.1:0\"\n";

/// The status line and the `code` member of the answer to opening a session with `body`.
fn open(replica: &Replica, token: &str, body: &str) -> (String, Option<String>) {
    let (status, _, document) = post(replica.address, "/v1/sessions", Some(token), body);
    let document: Value = serde_json::from_slice(&document).unwrap_or(Value::Null);
    let code = document["code"].as_str().map(str::to_owned);
    (status, code)
}

#[test]
fn ses_3_3_a_time_zone_is_accepted_only_if_it_equals_a_name_of_the_engine_byte_for_byte() {
    let Some((mut configuration, publications, worker)) = serving("time-zones") else {
        return;
    };
    configuration.sessions.allow_client_time_zone = true;
    let replica = Replica::start(configuration, publications, worker);
    let token = token(replica.address, "analyst-1");
    let (status, code) = open(&replica, &token, r#"{"time_zone": "America/La_Paz"}"#);
    assert!(status.ends_with("200 OK"), "{status} {code:?}");
    for unknown in ["Mars/Olympus", "america/la_paz"] {
        let body = format!(r#"{{"time_zone": "{unknown}"}}"#);
        let (status, code) = open(&replica, &token, &body);
        assert!(status.contains(" 400 "), "{unknown}: {status}");
        assert_eq!(
            code.as_deref(),
            Some("ACC_SES_TIME_ZONE_UNKNOWN"),
            "{unknown}"
        );
    }
    replica.stop();
}

#[test]
fn ses_3_3_without_a_list_start_up_succeeds_and_opening_answers_unavailable() {
    let configuration = configuration("time-zones-unread", DEVELOPMENT);
    let missing = configuration
        .startup
        .storage
        .local_temporary
        .path
        .join("no-worker");
    let replica = Replica::start(configuration, Arc::new(Publications::new()), missing);
    let token = token(replica.address, "analyst-1");
    for _ in 0..2 {
        let (status, code) = open(&replica, &token, "");
        assert!(status.contains(" 503 "), "{status}");
        assert_eq!(code.as_deref(), Some("ACC_SES_UNAVAILABLE"));
    }
    replica.stop();
}
