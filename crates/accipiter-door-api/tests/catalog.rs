//! The functions over the catalog of a user through the API door, with a test catalog behind
//! the core: what the door reads of a request, the headers of its answers, and the one record of
//! each request (DIS-2.3, DIS-2.4a, DIS-3.1b, DIS-10.2, API-2.3a, API-7).

#![cfg(test)]

mod common;

use accipiter_core::KnownVersions;
use accipiter_core::interfaces::{AuditEvent, DiscoverEnd, Status};
use axum::http::StatusCode;
use common::*;
use serde_json::{Value, json};

const CATALOG: &str = "/v1/catalog";
const ELEMENT: &str = "/v1/catalog/element";
const COMBINABLE: &str = "/v1/catalog/combinable";
const SEARCH: &str = "/v1/catalog/search";
const CHANGES: &str = "/v1/catalog/changes";
const ENERGY: &str = r#"{"kind": "metric", "reference": "ENERGY"}"#;

fn call(door: &Harness, method: &str, path: &str, more: &[(&str, &str)], body: &str) -> Reply {
    let authorization = bearer(ALL_TOKEN);
    let mut headers = vec![("authorization", authorization.as_str())];
    if !body.is_empty() {
        headers.push(("content-type", "application/json"));
    }
    headers.extend_from_slice(more);
    door.send(request(method, path, &headers, body))
}

fn get(door: &Harness, path: &str, more: &[(&str, &str)]) -> Reply {
    call(door, "GET", path, more, "")
}

fn json_of(reply: &Reply) -> Value {
    assert_eq!(reply.status, StatusCode::OK);
    assert_eq!(reply.header("content-type"), Some("application/json"));
    serde_json::from_slice(&reply.body).unwrap()
}

/// The code and the location of a problem.
fn refusal(reply: &Reply) -> (String, Value) {
    (reply.code(), reply.problem()["location"].clone())
}

/// The end records, which are all the records of the discover functions.
fn ends(door: &Harness) -> Vec<DiscoverEnd> {
    let events = door.data.audit.events().into_iter();
    events
        .map(|event| match event {
            AuditEvent::DiscoverEnd(end) => *end,
            other => panic!("only end records, not {other:?}"),
        })
        .collect()
}

fn etag() -> String {
    format!("\"{TEST_CATALOG_VERSION}\"")
}

#[test]
fn api_7_1_api_7_2_the_catalog_carries_its_version_and_its_language() {
    let door = Harness::start(Mode::Direct);
    let reply = get(&door, CATALOG, &[("accept-language", "de")]);
    let page = json_of(&reply);
    assert_eq!(page["contract"], "accipiter.catalog");
    assert_eq!(page["catalog_version"], TEST_CATALOG_VERSION);
    assert_eq!(page["datasets"], json!([]));
    assert_eq!(page["metrics"], json!([{"reference": "ENERGY"}]));
    assert_eq!(reply.header("etag"), Some(etag().as_str()));
    assert_eq!(reply.header("vary"), Some("Accept-Language"));
    assert_eq!(reply.header("content-language"), Some("de"));
    assert_eq!(reply.header("cache-control"), Some("no-store"));
}

// Covers: behavior/discover/catalog.md#7
#[test]
fn api_7_1_an_equal_if_none_match_answers_304_without_a_body() {
    let door = Harness::start(Mode::Direct);
    let (strong, weak) = (etag(), format!("W/{}", etag()));
    let listed = format!("\"other\", {weak}");
    for known in [strong.as_str(), &weak, &listed, "*"] {
        let headers = [("if-none-match", known), ("accept-language", "fr")];
        let reply = get(&door, CATALOG, &headers);
        assert_eq!(reply.status, StatusCode::NOT_MODIFIED, "{known}");
        assert_eq!(reply.body, b"");
        assert_eq!(reply.header("etag"), Some(etag().as_str()));
        assert_eq!(reply.header("vary"), Some("Accept-Language"));
        assert_eq!(reply.header("content-language"), Some("fr"));
    }
    let two = [("if-none-match", "\"other\""), ("if-none-match", &strong)];
    assert_eq!(get(&door, CATALOG, &two).status, StatusCode::NOT_MODIFIED);
    for other in ["\"other\"", TEST_CATALOG_VERSION, "", "\""] {
        let reply = get(&door, CATALOG, &[("if-none-match", other)]);
        assert_eq!(reply.status, StatusCode::OK, "{other}");
    }
    let ends = ends(&door);
    assert_eq!(ends.len(), 9);
    assert!(ends.iter().all(|end| end.status == Status::Ok));
}

#[test]
fn dis_2_4a_the_parameters_reach_the_catalog() {
    let door = Harness::start(Mode::Direct);
    json_of(&get(
        &door,
        "/v1/catalog?view=list&limit=7&cursor=next",
        &[],
    ));
    let (languages, page) = door.data.discover.catalogs.asked().remove(0);
    let page = page.unwrap();
    assert_eq!(languages, None);
    assert_eq!(page.view, accipiter_core::CatalogView::List);
    assert_eq!(
        (page.limit.get(), page.cursor.as_deref()),
        (7, Some("next"))
    );
    assert_eq!(page.known, KnownVersions::These(Vec::new()));
}

// Covers: behavior/discover/catalog.md#31
#[test]
fn dis_3_1c_a_request_that_is_not_valid_never_answers_304() {
    let door = Harness::start(Mode::Direct);
    let known = [("if-none-match", "*")];
    let limit = get(&door, "/v1/catalog?limit=0", &known);
    assert_eq!(limit.status, StatusCode::BAD_REQUEST);
    let expected = ("ACC_DIS_REQUEST_INVALID".to_owned(), json!("/limit"));
    assert_eq!(refusal(&limit), expected);
    let view = get(&door, "/v1/catalog?view=x&limit=0", &known);
    assert_eq!(refusal(&view).1, "/view");
    let cursor = get(&door, "/v1/catalog?cursor=damaged", &known);
    assert_eq!(cursor.code(), "ACC_DIS_CURSOR_INVALID");
    let unknown = get(&door, "/v1/catalog?page=2", &known);
    assert_eq!(unknown.code(), "ACC_API_UNKNOWN_PARAMETER");
    let codes: Vec<Status> = ends(&door).into_iter().map(|end| end.status).collect();
    let expected = [
        "ACC_DIS_REQUEST_INVALID",
        "ACC_DIS_REQUEST_INVALID",
        "ACC_DIS_CURSOR_INVALID",
        "ACC_API_UNKNOWN_PARAMETER",
    ];
    assert_eq!(
        codes,
        expected.map(|code| Status::Error { code: code.into() })
    );
}

#[test]
fn dis_3_1a_an_element_and_what_combines_answer_with_their_language() {
    let door = Harness::start(Mode::Direct);
    let german = [
        ("accept-language", "de-CH"),
        ("accept-language", "fr;q=0.5"),
    ];
    let element = call(&door, "POST", ELEMENT, &german, ENERGY);
    let body = json_of(&element);
    assert_eq!(body["kind"], "metric");
    assert_eq!(body["element"], json!({"reference": "ENERGY"}));
    let combinable = call(
        &door,
        "POST",
        COMBINABLE,
        &german,
        r#"{"metrics": ["ENERGY"]}"#,
    );
    assert_eq!(json_of(&combinable)["more_ambiguous_paths"], false);
    for reply in [element, combinable] {
        assert_eq!(reply.header("vary"), Some("Accept-Language"));
        assert_eq!(reply.header("content-language"), Some("de-CH, fr;q=0.5"));
        assert!(reply.header("etag").is_none());
    }
}

// Covers: behavior/discover/catalog.md#15
#[test]
fn dis_3_1b_an_invalid_body_answers_the_place_of_what_is_wrong() {
    let door = Harness::start(Mode::Direct);
    for (path, body, location) in [
        (ELEMENT, r#"{"kind": "table", "reference": "X"}"#, "/kind"),
        (ELEMENT, r#"{"kind": "metric"}"#, "/reference"),
        (
            ELEMENT,
            r#"{"kind": "metric", "reference": "X", "a/b": 1}"#,
            "/a~1b",
        ),
        (ELEMENT, "[]", ""),
        (ELEMENT, "", ""),
        (COMBINABLE, r#"{"metrics": []}"#, "/metrics"),
        (COMBINABLE, r#"{"metrics": ["X", "X"]}"#, "/metrics/1"),
    ] {
        let reply = call(&door, "POST", path, &[], body);
        assert_eq!(reply.status, StatusCode::BAD_REQUEST);
        let expected = ("ACC_DIS_REQUEST_INVALID".to_owned(), json!(location));
        assert_eq!(refusal(&reply), expected, "{path} {body}");
    }
    assert_eq!(door.data.discover.catalogs.asked(), []);
    assert!(ends(&door).iter().all(|end| end.model.is_none()));
}

#[test]
fn dis_1_3_a_reference_that_is_not_there_answers_404() {
    let door = Harness::start(Mode::Direct);
    let body = r#"{"kind": "metric", "reference": "HIDDEN"}"#;
    let reply = call(&door, "POST", ELEMENT, &[], body);
    assert_eq!(reply.status, StatusCode::NOT_FOUND);
    assert_eq!(reply.code(), "ACC_DIS_NOT_FOUND");
    assert!(!String::from_utf8(reply.body).unwrap().contains("HIDDEN"));
}

#[test]
fn api_2_3a_a_ticket_comes_once_from_the_header_or_from_the_body() {
    let door = Harness::start(Mode::Direct);
    let ticket = [("accipiter-session", "ticket")];
    let in_body = r#"{"kind": "metric", "reference": "ENERGY", "session": "ticket"}"#;
    json_of(&get(&door, CATALOG, &ticket));
    json_of(&call(&door, "POST", ELEMENT, &ticket, ENERGY));
    json_of(&call(&door, "POST", ELEMENT, &[], in_body));
    json_of(&call(&door, "POST", ELEMENT, &[], ENERGY));
    let sessions: Vec<bool> = ends(&door)
        .iter()
        .map(|end| end.context.session_id.is_some())
        .collect();
    assert_eq!(sessions, [true, true, true, false]);
    let malformed = |place: &str| ("ACC_REC_REQUEST_MALFORMED".to_owned(), json!(place));
    let both = call(&door, "POST", ELEMENT, &ticket, in_body);
    assert_eq!(refusal(&both), malformed("/session"));
    let twice = [ticket[0], ticket[0]];
    assert_eq!(refusal(&get(&door, CATALOG, &twice)), malformed(""));
    let reply = call(
        &door,
        "POST",
        COMBINABLE,
        &twice,
        r#"{"metrics": ["ENERGY"]}"#,
    );
    assert_eq!(refusal(&reply), malformed(""));
    let body = call(&door, "POST", ELEMENT, &twice, "{}");
    assert_eq!(body.code(), "ACC_DIS_REQUEST_INVALID", "the body first");
}

#[test]
fn rec_2_5_a_body_over_the_limit_is_refused_after_its_token() {
    let door = Harness::start(Mode::Upstream(None));
    let large = " ".repeat(2 << 20);
    for path in [ELEMENT, COMBINABLE, SEARCH] {
        let reply = call(&door, "POST", path, &[], &large);
        assert_eq!(reply.code(), "ACC_REC_REQUEST_TOO_LARGE");
        let headers = [("content-type", "application/json")];
        let reply = door.send(request("POST", path, &headers, &large));
        assert_eq!(reply.code(), "ACC_IDN_TOKEN_MISSING");
    }
}

#[test]
fn dis_8_3a_the_news_answer_without_reading_the_session_nor_a_language() {
    let door = Harness::start(Mode::Direct);
    let headers = [
        ("accipiter-session", "ticket"),
        ("accipiter-session", "ticket"),
        ("accept-language", "de"),
    ];
    let reply = get(&door, CHANGES, &headers);
    let news = json_of(&reply);
    let expected = json!({"model": "a".repeat(64), "previous_model": null, "changes": []});
    assert_eq!(news, expected);
    assert!(reply.header("content-language").is_none());
    let end = ends(&door).remove(0);
    assert_eq!(end.action, "catalogChanges");
    assert!(end.context.session_id.is_none());
}

#[test]
fn aud_2_2_each_refusal_of_the_door_has_the_one_record_of_the_function() {
    let door = Harness::start(Mode::Direct);
    let query = bearer(QUERY_TOKEN);
    let scope = door.get(CATALOG, &[("authorization", &query)]);
    assert_eq!(scope.status, StatusCode::FORBIDDEN);
    assert_eq!(scope.code(), "ACC_IDN_SCOPE_INSUFFICIENT");
    let missing = door.get(CATALOG, &[]);
    assert_eq!(missing.status, StatusCode::UNAUTHORIZED);
    let text = [("content-type", "text/plain")];
    let typed = call(&door, "POST", ELEMENT, &text, "");
    assert_eq!(typed.code(), "ACC_API_UNSUPPORTED_MEDIA_TYPE");
    let actions: Vec<&str> = ends(&door).iter().map(|end| end.action).collect();
    assert_eq!(actions, ["getCatalog", "getCatalog", "getCatalogElement"]);
}

#[test]
fn dis_1_6_every_function_requires_the_scope_of_discover() {
    let door = Harness::start(Mode::Direct);
    let authorization = bearer(QUERY_TOKEN);
    for (method, path, body) in [
        ("GET", CATALOG, ""),
        ("GET", CHANGES, ""),
        ("POST", ELEMENT, ENERGY),
        ("POST", COMBINABLE, r#"{"metrics": ["ENERGY"]}"#),
        ("POST", SEARCH, r#"{"text": "energy"}"#),
    ] {
        let headers = [
            ("authorization", authorization.as_str()),
            ("content-type", "application/json"),
        ];
        let reply = door.send(request(method, path, &headers, body));
        assert_eq!(reply.status, StatusCode::FORBIDDEN, "{path}");
        assert_eq!(reply.code(), "ACC_IDN_SCOPE_INSUFFICIENT", "{path}");
    }
    assert_eq!(door.data.discover.catalogs.asked(), []);
}

#[test]
fn dis_4_5a_a_search_answers_its_matches_with_their_language() {
    let door = Harness::start(Mode::Direct);
    let headers = [("accept-language", "de"), ("accipiter-session", "ticket")];
    let reply = call(&door, "POST", SEARCH, &headers, r#"{"text": "energy"}"#);
    let expected = json!({
        "catalog_version": TEST_CATALOG_VERSION,
        "model": "a".repeat(64),
        "language": "de",
        "matches": [{"kind": "metric", "reference": "ENERGY", "matched_in": "name"}],
    });
    assert_eq!(json_of(&reply), expected);
    assert_eq!(reply.header("vary"), Some("Accept-Language"));
    assert_eq!(reply.header("content-language"), Some("de"));
    assert_eq!(reply.header("cache-control"), Some("no-store"));
    assert!(reply.header("etag").is_none());
    let end = ends(&door).remove(0);
    assert_eq!(end.action, "searchCatalog");
    assert!(end.context.session_id.is_some());
}

#[test]
fn dis_4_5a_an_invalid_search_answers_the_place_of_what_is_wrong() {
    let door = Harness::start(Mode::Direct);
    for (body, location) in [
        ("{}", "/text"),
        (r#"{"text": 7}"#, "/text"),
        (r#"{"text": "marker", "limit": "5"}"#, "/limit"),
        (r#"{"text": "marker", "limit": 1.5}"#, "/limit"),
        (r#"{"text": "marker", "limit": null}"#, "/limit"),
        (r#"{"text": "marker", "cursor": 5}"#, "/cursor"),
        (r#"{"text": "marker", "more": 5}"#, "/more"),
    ] {
        let reply = call(&door, "POST", SEARCH, &[], body);
        assert_eq!(reply.status, StatusCode::BAD_REQUEST);
        let expected = ("ACC_DIS_REQUEST_INVALID".to_owned(), json!(location));
        assert_eq!(refusal(&reply), expected, "{body}");
        assert!(!String::from_utf8(reply.body).unwrap().contains("marker"));
    }
    let cursor = r#"{"text": "marker", "cursor": "damaged"}"#;
    let cursor = call(&door, "POST", SEARCH, &[], cursor);
    assert_eq!(cursor.code(), "ACC_DIS_CURSOR_INVALID");
}
