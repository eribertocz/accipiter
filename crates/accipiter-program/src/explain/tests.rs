//! The output of the simulator, with a key source given in the test: no network (IDN-13).

use accipiter_core::{DevelopmentTokenIssuer, DevelopmentTokenRequest, SeededRandomness};
use accipiter_door_api::routes::ROUTES;
use accipiter_identity::{
    DevelopmentIssuer, DevelopmentKeySource, Environment, IdentitySettings, RawIdentitySection,
    StaticKeySource,
};

use super::*;

const NOW: i128 = 1_800_000_000;

fn at(seconds: i128) -> UtcTimestamp {
    UtcTimestamp::from_unix_nanoseconds(seconds * 1_000_000_000)
}

fn settings(resource: &str) -> IdentitySettings {
    let text = format!("resource = \"{resource}\"\ndev_issuer = true\n");
    let raw: RawIdentitySection = toml::from_str(&text).unwrap();
    IdentitySettings::check(raw, Environment::Test).unwrap()
}

/// A validator for `https://a.test.example` with the test issuer of `seed`.
fn validator(seed: u64) -> JwtValidator<DevelopmentKeySource<StaticKeySource>> {
    let settings = settings("https://a.test.example");
    let issuer = DevelopmentIssuer::generate(&settings, &SeededRandomness::new(seed))
        .unwrap()
        .unwrap();
    let keys = issuer.key_source(StaticKeySource::new());
    JwtValidator::new(settings, keys)
}

/// A token of the test issuer of `seed` for `resource`.
fn token(seed: u64, resource: &str) -> AccessToken {
    let settings = settings(resource);
    let issuer = DevelopmentIssuer::generate(&settings, &SeededRandomness::new(seed))
        .unwrap()
        .unwrap();
    let body = br#"{"subject":"alice","scopes":["accipiter:query","other"],"roles":["analyst"],"attributes":{"zone":"north"},"lifetime_seconds":600}"#;
    let request = DevelopmentTokenRequest::from_json(body).unwrap();
    issuer
        .issue(&request, at(NOW), &SeededRandomness::new(5))
        .unwrap()
        .access_token
}

fn checks_until(last: &str) -> String {
    let mut text = String::new();
    for check in Check::ALL {
        if check.name() == last {
            break;
        }
        let _ = writeln!(text, "ok {}", check.name());
    }
    text
}

#[test]
fn idn_13_1_a_valid_token_shows_every_check_and_the_identity() {
    let outcome = explain(&validator(1), &token(1, "https://a.test.example"), at(NOW));
    assert_eq!(outcome.status, 0);
    let lines: Vec<&str> = outcome.text.lines().collect();
    assert_eq!(lines.len(), 16);
    assert_eq!(lines[..13].join("\n") + "\n", checks_until("-"));
    let identity = lines[13].strip_prefix("identity: ").unwrap();
    let identity: serde_json::Value = serde_json::from_str(identity).unwrap();
    assert_eq!(
        identity,
        serde_json::json!({
            "actor": null,
            "attributes": {"zone": "north"},
            "expires_at": "2027-01-15T08:10:00Z",
            "issuer_id": "dev",
            "lane": "screen",
            "roles": ["analyst"],
            "scopes": ["accipiter:query"],
            "subject": "alice",
            "token_id": identity["token_id"].as_str().unwrap(),
            "user_type": "internal",
        })
    );
    assert_eq!(lines[14], r#"dropped_scopes: ["<foreign>"]"#);
    assert_eq!(
        lines[15],
        r#"security_context: {"attributes":{"zone":"north"},"roles":["analyst"],"subject":"dev:alice"}"#
    );
}

#[test]
fn idn_13_4_the_lines_stop_at_the_first_failing_check() {
    let signed_by_other = explain(&validator(1), &token(2, "https://a.test.example"), at(NOW));
    assert_eq!(
        signed_by_other.text,
        checks_until("signature") + "FAIL signature ACC_IDN_SIGNATURE_INVALID\n"
    );
    assert_eq!(signed_by_other.status, 1);
    let other_audience = explain(&validator(1), &token(1, "https://b.test.example"), at(NOW));
    assert_eq!(
        other_audience.text,
        checks_until("audience") + "FAIL audience ACC_IDN_AUDIENCE_MISMATCH\n"
    );
    let expired = explain(
        &validator(1),
        &token(1, "https://a.test.example"),
        at(NOW + 3600),
    );
    assert_eq!(
        expired.text,
        checks_until("validity") + "FAIL validity ACC_IDN_TOKEN_EXPIRED\n"
    );
    let malformed = explain(&validator(1), &AccessToken::new("a.b".to_owned()), at(NOW));
    assert_eq!(
        malformed.text,
        "ok size\nFAIL format ACC_IDN_TOKEN_MALFORMED\n"
    );
}

#[test]
fn mcp_2_4b_the_audience_line_names_the_door_when_the_doors_differ() {
    const MCP: &str = "https://a.test.example:8444/mcp";
    let settings = settings("https://a.test.example").with_mcp_resource(MCP.to_owned());
    let randomness = SeededRandomness::new(1);
    let issuer = DevelopmentIssuer::generate(&settings, &randomness)
        .unwrap()
        .unwrap();
    let validator = JwtValidator::new(settings, issuer.key_source(StaticKeySource::new()));
    for (resource, door) in [("https://a.test.example", "api"), (MCP, "mcp")] {
        let body = format!("{{\"subject\":\"alice\",\"resource\":\"{resource}\"}}");
        let request = DevelopmentTokenRequest::from_json(body.as_bytes()).unwrap();
        let token = issuer.issue(&request, at(NOW), &randomness).unwrap();
        let accepted = explain(&validator, &token.access_token, at(NOW));
        assert_eq!(accepted.status, 0);
        let audience = accepted.text.lines().find(|line| line.contains("audience"));
        assert_eq!(audience, Some(format!("ok audience {door}").as_str()));
        let expired = explain(&validator, &token.access_token, at(NOW + 7200));
        let named = checks_until("validity").replace("audience", &format!("audience {door}"));
        assert_eq!(
            expired.text,
            named + "FAIL validity ACC_IDN_TOKEN_EXPIRED\n"
        );
    }
}

#[test]
fn idn_13_4_a_dpop_bound_token_fails_the_sender_check() {
    let settings = settings("https://a.test.example");
    let issuer = DevelopmentIssuer::generate(&settings, &SeededRandomness::new(1))
        .unwrap()
        .unwrap();
    let mut attributes = serde_json::Map::new();
    attributes.insert("cnf".to_owned(), serde_json::json!({"jkt": "thumbprint"}));
    let request = DevelopmentTokenRequest {
        subject: "alice".to_owned(),
        scopes: Vec::new(),
        roles: Vec::new(),
        attributes,
        lifetime_seconds: 600,
        resource: None,
    };
    let bound = issuer
        .issue(&request, at(NOW), &SeededRandomness::new(5))
        .unwrap()
        .access_token;
    let outcome = explain(&validator(1), &bound, at(NOW));
    assert_eq!(
        outcome.text,
        checks_until("sender") + "FAIL sender ACC_IDN_SENDER_PROOF_INVALID\n"
    );
    assert_eq!(outcome.status, 1);
}

#[test]
fn idn_13_3_the_output_never_contains_the_token() {
    for (seed, now) in [(1, NOW), (2, NOW), (1, NOW + 3600)] {
        let token = token(seed, "https://a.test.example");
        let outcome = explain(&validator(1), &token, at(now));
        for part in token.expose().split('.') {
            assert!(!outcome.text.contains(part));
        }
    }
}

#[test]
fn idn_13_2_no_door_offers_the_simulator() {
    // `/v1/explain` explains a query (0.8.0), not a token: no route reads a token to explain.
    assert!(ROUTES.iter().all(|route| {
        let path = route.path().as_str();
        !path.contains("identity")
            && !path.contains("token")
            && !route.operation().contains("dentity")
    }));
}

#[test]
fn idn_13_4_one_final_line_break_of_the_token_file_is_removed() {
    let directory = std::env::temp_dir().join(format!("accipiter-explain-{}", std::process::id()));
    std::fs::create_dir_all(&directory).unwrap();
    for (content, expected) in [
        ("a.b.c\n", "a.b.c"),
        ("a.b.c\r\n", "a.b.c"),
        ("a.b.c\n\n", "a.b.c\n"),
        (" a ", " a "),
    ] {
        let path = directory.join("token");
        std::fs::write(&path, content).unwrap();
        assert_eq!(read_token(&path).unwrap().expose(), expected);
    }
    assert!(read_token(&directory.join("missing")).is_none());
    std::fs::remove_dir_all(&directory).unwrap();
}
