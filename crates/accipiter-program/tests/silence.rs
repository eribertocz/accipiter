//! Silence about what is hidden (TST-2.5; test case 13b of `testing.md`): for every route that
//! returns an object by identifier, the answer to an object of another profile and to one that
//! does not exist is byte-identical, except its `request_id`.
//!
//! The routes are read from `spec/doors/api/openapi.yaml` by this test, so that a new route joins
//! it without being listed: every operation whose path has the segment `{id}`, the identifier of
//! an object, and every operation under `/v1/sessions/current`, the routes that read the ticket
//! of `Accipiter-Session` (SES-5.7). Each is asked by a profile of TST-2.4a that holds one of its
//! scopes, other than the first reader, which owns the objects: a request it ran and its session.
//! A route that still answers 501 is reported as skipped, by name.
//!
//! The scopes of the detailed levels of a receipt give the receipts of every identity (RCP-6.4,
//! RCP-6.5): nothing is hidden from who holds them. There the holder receives the object, and
//! the answers compared are those of a profile that does not hold the scope.

#![cfg(test)]

mod discover_support;
mod isolation_support;
mod session_pin_support;

use std::fs;
use std::path::PathBuf;

use accipiter_contracts::base64;
use isolation_support::exchanges::{Answer, Call};
use isolation_support::{Profile, Replica, question};
use serde_json::{Value, json};

/// A `request_id` no request ever had.
const ABSENT_ID: &str = "0193a1b2-7c3d-7e4f-8a5b-6c7d8e9f0a1b";

/// One operation of the API description.
#[derive(Debug)]
struct Route {
    method: String,
    path: String,
    scopes: Vec<String>,
}

/// Every operation of `openapi.yaml`, with its path and the scopes it accepts.
fn operations() -> Vec<Route> {
    let file = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../spec/doors/api/openapi.yaml");
    let text = fs::read_to_string(file).unwrap();
    let mut routes: Vec<Route> = Vec::new();
    let mut path = String::new();
    let mut in_scopes = false;
    for line in text.lines() {
        if let Some(found) = line
            .strip_prefix("  /")
            .and_then(|rest| rest.strip_suffix(':'))
        {
            path = format!("/{found}");
        } else if let Some(method) = ["get", "post", "put", "patch", "delete"]
            .into_iter()
            .find(|method| line == format!("    {method}:"))
        {
            let method = method.to_uppercase();
            let path = path.clone();
            routes.push(Route {
                method,
                path,
                scopes: Vec::new(),
            });
        } else if line.trim_end() == "      x-accipiter-scopes:" {
            in_scopes = true;
            continue;
        } else if let (true, Some(scope)) = (in_scopes, line.strip_prefix("      - ")) {
            routes
                .last_mut()
                .unwrap()
                .scopes
                .push(scope.trim().to_owned());
            continue;
        }
        in_scopes = false;
    }
    routes
}

/// The operations of TST-2.5.
fn routes_by_identifier() -> Vec<Route> {
    operations()
        .into_iter()
        .filter(|route| {
            route.path.split('/').any(|segment| segment == "{id}")
                || route.path.starts_with("/v1/sessions/current")
        })
        .collect()
}

/// `ticket` with another `jti`: a ticket of the same shape that was never issued.
fn absent_ticket(ticket: &str) -> String {
    let parts: Vec<&str> = ticket.split('.').collect();
    let mut payload: Value =
        serde_json::from_slice(&base64::decode_url(parts[1]).unwrap()).unwrap();
    payload["jti"] = json!(ABSENT_ID);
    let payload = base64::encode_url(&serde_json::to_vec(&payload).unwrap());
    format!("{}.{payload}.{}", parts[0], parts[2])
}

/// The answer as compared: its status, its content type and its body, with its own
/// `request_id` replaced by a mark.
fn compared(answer: &Answer) -> (u16, Option<String>, String) {
    let request_id = answer.header("accipiter-request-id").unwrap_or("<none>");
    let body = answer.text().replace(request_id, "<request_id>");
    (
        answer.status,
        answer.header("content-type").map(str::to_owned),
        body,
    )
}

/// What the owner holds: a request it ran and the ticket of its session.
struct Owned {
    request_id: String,
    ticket: String,
}

fn owned(replica: &Replica) -> Owned {
    let token = Some(replica.profile("reader-north").token.as_str());
    let body = question("total_amount", "json", "");
    let ran = replica.send(&Call::new("POST", "/v1/query", token).with_body(&body));
    assert_eq!(ran.status, 200, "{}", ran.text());
    let opened = replica.send(&Call::new("POST", "/v1/sessions", token));
    assert_eq!(opened.status, 200, "{}", opened.text());
    let ticket = opened.json()["ticket"].as_str().unwrap().to_owned();
    let described =
        replica.send(&Call::new("GET", "/v1/sessions/current", token).with_ticket(&ticket));
    assert_eq!(
        described.status,
        200,
        "the owner reads its session: {}",
        described.text()
    );
    Owned {
        request_id: ran.header("accipiter-request-id").unwrap().to_owned(),
        ticket,
    }
}

/// The answer of `route` asked with `token` for the object `id`, or with the ticket `ticket`.
fn ask(replica: &Replica, route: &Route, token: &str, id: &str, ticket: &str) -> Answer {
    let path = route.path.replace("{id}", id).replace("{n}", "1");
    let mut call = Call::new(&route.method, &path, Some(token));
    if route.path.starts_with("/v1/sessions/current") {
        call = call.with_ticket(ticket);
    }
    replica.send(&call)
}

/// The profiles that may ask, in order: any but the owner of the objects.
const CANDIDATES: [&str; 4] = [
    "reader-south",
    "second-issuer-reader",
    "auditor",
    "operator",
];

/// The routes whose scope gives the objects of every identity (RCP-6.4, RCP-6.5).
const OF_EVERY_IDENTITY: [&str; 2] = ["/v1/receipts/{id}/full", "/v1/receipts/{id}/technical"];

/// The first profile of [`CANDIDATES`] that holds one of the scopes of `route`, or, with
/// `holds` false, that holds none.
fn asker<'a>(replica: &'a Replica, route: &Route, holds: bool) -> Option<&'a Profile> {
    CANDIDATES
        .iter()
        .map(|name| replica.profile(name))
        .find(|profile| {
            let held = profile.fixture["scopes"].as_array().unwrap();
            let found = route
                .scopes
                .iter()
                .any(|scope| held.iter().any(|one| one == scope));
            found == holds
        })
}

/// Asks `route` for the object of the owner and for an absent one, and checks that both answers
/// are alike; the status of the answer, or `None` when the route was skipped.
fn check_route(replica: &Replica, route: &Route, owner: &Owned, absent: &str) -> Option<u16> {
    let name = format!("{} {}", route.method, route.path);
    let of_every_identity = OF_EVERY_IDENTITY.contains(&route.path.as_str());
    if of_every_identity {
        let holder = asker(replica, route, true).unwrap();
        let found = ask(
            replica,
            route,
            &holder.token,
            &owner.request_id,
            &owner.ticket,
        );
        assert_eq!(found.status, 200, "{name} as {}", holder.name);
    }
    let Some(profile) = asker(replica, route, !of_every_identity) else {
        println!("skipped: {name} (no profile of TST-2.4a holds its scopes)");
        return None;
    };
    let token = &profile.token;
    let foreign = ask(replica, route, token, &owner.request_id, &owner.ticket);
    let nonexistent = ask(replica, route, token, ABSENT_ID, absent);
    if foreign.status == 501 || nonexistent.status == 501 {
        println!("skipped: {name} (501)");
        return None;
    }
    assert_eq!(
        compared(&foreign),
        compared(&nonexistent),
        "{name} as {}",
        profile.name
    );
    let code = foreign.json()["code"].as_str().map(str::to_owned);
    println!(
        "checked: {name} as {} ({}, {code:?})",
        profile.name, foreign.status
    );
    Some(foreign.status)
}

#[test]
fn tst_2_5_another_profiles_object_and_an_absent_one_answer_alike() {
    let Some(replica) = Replica::start("silence") else {
        return;
    };
    let routes = routes_by_identifier();
    assert!(
        routes.len() >= 8,
        "the routes of TST-2.5 are read: {routes:?}"
    );
    let owner = owned(&replica);
    let absent = absent_ticket(&owner.ticket);
    let checked = routes
        .iter()
        .filter_map(|route| check_route(&replica, route, &owner, &absent))
        .count();
    assert!(
        checked > 0,
        "at least one route of TST-2.5 answers in this version"
    );
}
