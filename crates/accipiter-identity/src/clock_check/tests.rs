use std::collections::BTreeMap;

use accipiter_ports::{TestClock, UtcTimestamp};

use super::*;
use crate::configuration::{Environment, RawIdentitySection};
use crate::fetching::{FormPost, HttpsResponse, TransportFailure};

/// 2026-11-28T12:00:00Z.
const NOW: i128 = 1_795_867_200 * NANOSECONDS_PER_SECOND;

const CONFIGURATION: &str = r#"
[identity]
resource = "https://a.test.example"

[[identity.issuers]]
id = "company"
issuer = "https://company.test.example"
user_type = "internal"
lane = "screen"
advertise = false
algorithms = ["EdDSA"]
max_scopes = ["accipiter:query"]
clock_tolerance_seconds = 60
expected_audience = "https://a.test.example"

[[identity.issuers]]
id = "partners"
issuer = "https://partners.test.example"
user_type = "external"
lane = "external"
advertise = false
algorithms = ["EdDSA"]
max_scopes = ["accipiter:query"]
clock_tolerance_seconds = 10
jwks_uri = "https://keys.test.example/certs"
expected_audience = "https://a.test.example"
"#;

#[derive(serde::Deserialize)]
struct Document {
    identity: RawIdentitySection,
}

/// Issuers simulated in memory: the `Date` each discovery address answers with.
struct Issuers(BTreeMap<&'static str, Option<&'static str>>);

impl HttpsTransport for Issuers {
    fn get(&self, address: &str, _: FetchLimits) -> Result<HttpsResponse, TransportFailure> {
        let date = self.0.get(address).ok_or(TransportFailure::Connection)?;
        let response = HttpsResponse::new(200, None, b"{}".to_vec());
        Ok(match date {
            Some(date) => response.with_date((*date).to_owned()),
            None => response,
        })
    }

    fn post_form(
        &self,
        _: &str,
        _: &FormPost,
        _: FetchLimits,
    ) -> Result<HttpsResponse, TransportFailure> {
        Err(TransportFailure::Connection)
    }
}

fn skews(answers: &[(&'static str, Option<&'static str>)]) -> Vec<ClockSkew> {
    let raw = toml::from_str::<Document>(CONFIGURATION).unwrap().identity;
    let settings = IdentitySettings::check(raw, Environment::Test).unwrap();
    let clock = TestClock::new(UtcTimestamp::from_unix_nanoseconds(NOW));
    clock_skews(
        &settings,
        &Issuers(answers.iter().copied().collect()),
        &clock,
    )
}

const COMPANY: &str = "https://company.test.example/.well-known/openid-configuration";
const PARTNERS: &str = "https://partners.test.example/.well-known/oauth-authorization-server";

#[test]
fn ops_1_4_a_date_above_the_tolerance_of_its_issuer_is_reported() {
    let found = skews(&[
        (COMPANY, Some("Sat, 28 Nov 2026 12:01:01 GMT")),
        (PARTNERS, Some("Sat, 28 Nov 2026 11:59:49 GMT")),
    ]);
    assert_eq!(
        found,
        [
            ClockSkew {
                issuer_id: IssuerId::new("company".to_owned()).unwrap(),
                difference_seconds: 61,
            },
            ClockSkew {
                issuer_id: IssuerId::new("partners".to_owned()).unwrap(),
                difference_seconds: 11,
            },
        ]
    );
}

#[test]
fn ops_1_4_a_date_within_the_tolerance_is_not_reported() {
    let found = skews(&[
        (COMPANY, Some("Sat, 28 Nov 2026 12:01:00 GMT")),
        (PARTNERS, Some("Sat, 28 Nov 2026 11:59:50 GMT")),
    ]);
    assert_eq!(found, []);
}

#[test]
fn ops_1_4_no_valid_date_and_no_answer_raise_nothing() {
    assert_eq!(skews(&[(COMPANY, None)]), []);
    assert_eq!(
        skews(&[(COMPANY, Some("Sunday, 06-Nov-94 08:49:37 GMT"))]),
        []
    );
    assert_eq!(
        skews(&[(COMPANY, Some("Sat, 28 Nov 2026 12:01:01 UTC"))]),
        []
    );
    assert_eq!(skews(&[]), []);
}

#[test]
fn ops_1_4_the_imf_fixdate_of_rfc_9110() {
    assert_eq!(
        imf_fixdate("Sun, 06 Nov 1994 08:49:37 GMT"),
        Some(784_111_777 * NANOSECONDS_PER_SECOND)
    );
    assert_eq!(imf_fixdate("Sun, 06 Nov 1994 08:49:37"), None);
    assert_eq!(imf_fixdate("Xyz, 06 Nov 1994 08:49:37 GMT"), None);
    assert_eq!(imf_fixdate("Sun, 6 Nov 1994 08:49:37 GMT"), None);
}
