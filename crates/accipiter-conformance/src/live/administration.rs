//! What the runner does as the administrator and the auditor of the replica: it activates models,
//! reads the audit log and sees what the replica did by itself. It asks the API door, like
//! anyone.

use std::collections::BTreeMap;
use std::time::Duration;

use accipiter_contracts::calendar::{FractionDigits, utc_date_time_text};
use serde_json::{Map, Value, json};

use super::configuration::Ports;
use super::doors::audience;
use super::http::{Answer, Request, send};
use super::identity::{Identity, TokenForm};
use super::issuer::Issuers;
use super::time::{InjectedClock, wait_at_most, wait_for};
use crate::case::Door;
use crate::clock::SECOND;
use crate::failure::Failure;

/// How far a search of the audit log goes on each side of the instant now: more than any case
/// advances the clock.
const AROUND: i128 = 30 * 86_400 * SECOND;

/// The longest wait for the records of a request that was answered.
const PATIENCE: Duration = Duration::from_secs(5);

/// The records of one page (AUD-8.1a).
const PAGE: u64 = 500;

/// The scopes of the runner.
const SCOPES: [&str; 3] = ["accipiter:admin", "accipiter:audit", "accipiter:discover"];

/// The event of a publication that Mergus withdrew (CCH-6.4).
const WITHDRAWN: &str = "publication_withdrawn";

/// What the runner needs to ask the replica by itself.
#[derive(Clone, Copy)]
pub struct Administration<'a> {
    /// The ports of the doors.
    pub ports: Ports,
    /// The issuers, one of which gives the runner its token.
    pub issuers: &'a Issuers,
    /// The clock of the case.
    pub clock: &'a InjectedClock,
}

impl Administration<'_> {
    /// Registers, proposes and activates the model `text`.
    ///
    /// # Errors
    ///
    /// [`Failure`] with the code of the step that was refused.
    pub fn activate(&self, text: &str) -> Result<(), Failure> {
        let entry = self.post("/v1/admin/models", Some(&json!({ "model": text })))?;
        let version = text_at(&entry, "version").unwrap_or_default();
        for step in ["propose", "activate"] {
            self.post(&format!("/v1/admin/models/{version}/{step}"), None)?;
        }
        Ok(())
    }

    /// Waits until the replica offers the publication `manifest`: a new session pins it.
    ///
    /// # Errors
    ///
    /// [`Failure`] when it does not.
    pub fn wait_for_publication(&self, manifest: &str) -> Result<(), Failure> {
        wait_for("the publication adopted", || {
            let session = self.ask("POST", "/v1/sessions", None, None)?;
            let offered = text_at(&document(&session), "manifest_id") == Some(manifest);
            Ok(offered.then_some(()))
        })
    }

    /// Waits until the replica read the marker of the publication `manifest`, which it records.
    ///
    /// # Errors
    ///
    /// [`Failure`] when it does not.
    pub fn wait_for_withdrawal(&self, manifest: &str) -> Result<(), Failure> {
        wait_for("the publication withdrawn", || {
            let records = self.records()?;
            let texts = records.iter().map(Value::to_string);
            let mut texts = texts.filter(|text| text.contains(WITHDRAWN));
            Ok(texts.any(|text| text.contains(manifest)).then_some(()))
        })
    }

    /// Waits until the replica did what was due since the clock moved: it reads the list of the
    /// closed sessions again, without which it refuses every ticket (SES-7.3). Without an active
    /// model there is no session to refuse.
    ///
    /// # Errors
    ///
    /// [`Failure`] when it does not.
    pub fn wait_after_advance(&self) -> Result<(), Failure> {
        wait_for("the closed sessions read", || {
            let session = self.ask("POST", "/v1/sessions", None, None)?;
            let Some(ticket) = text_at(&document(&session), "ticket").map(str::to_owned) else {
                return Ok((session.status != 503).then_some(()));
            };
            let described = self.ask("GET", "/v1/sessions/current", None, Some(ticket))?;
            Ok((described.status == 200).then_some(()))
        })
    }

    /// The records of the request `request_id`, in the order of their chain, once there are at
    /// least `expected` and the last one ends the request, or those there are after a while.
    ///
    /// # Errors
    ///
    /// [`Failure`] when the audit log cannot be read.
    pub fn records_of(&self, request_id: &str, expected: u64) -> Result<Vec<Value>, Failure> {
        let mut found = Vec::new();
        wait_at_most(PATIENCE, || {
            found = self.records()?;
            found.retain(|record| text_at(record, "request_id") == Some(request_id));
            let number = u64::try_from(found.len()).unwrap_or(u64::MAX);
            let has_ended = found
                .last()
                .is_none_or(|last| text_at(last, "phase") != Some("start"));
            Ok((number >= expected && has_ended).then_some(()))
        })?;
        Ok(found)
    }

    /// Every record of the audit log, in the order of their chain.
    fn records(&self) -> Result<Vec<Value>, Failure> {
        let now = self.clock.now();
        let instant = |at| utc_date_time_text(at, FractionDigits::None);
        let mut search = Map::from_iter([
            ("from".to_owned(), json!(instant(now - AROUND))),
            ("to".to_owned(), json!(instant(now + AROUND))),
            ("limit".to_owned(), json!(PAGE)),
        ]);
        let mut records = Vec::new();
        loop {
            let body = Value::Object(search.clone());
            let page = self.post("/v1/audit/search", Some(&body))?;
            let found = page.get("records").and_then(Value::as_array);
            records.extend(found.into_iter().flatten().cloned());
            let Some(cursor) = text_at(&page, "next_cursor") else {
                records.sort_by_key(|record| record.get("seq").and_then(Value::as_u64));
                return Ok(records);
            };
            search.insert("cursor".to_owned(), json!(cursor));
        }
    }

    /// The document that answers a `POST` that succeeds.
    fn post(&self, path: &str, body: Option<&Value>) -> Result<Value, Failure> {
        let answer = self.ask("POST", path, body, None)?;
        let document = document(&answer);
        if (200..300).contains(&answer.status) {
            return Ok(document);
        }
        let code = text_at(&document, "code").unwrap_or("no code");
        let reason = format!("{} {code}", answer.status);
        Err(Failure::new(format!("ask {path}"), reason))
    }

    /// The answer of the API door to the runner.
    fn ask(
        &self,
        method: &'static str,
        path: &str,
        body: Option<&Value>,
        ticket: Option<String>,
    ) -> Result<Answer, Failure> {
        let audience = audience(Door::Api, self.ports);
        let now = self.clock.seconds();
        let token = self.issuers.token(&runner(), &audience, now)?;
        let mut headers = vec![("Authorization", format!("Bearer {token}"))];
        headers.extend(ticket.map(|ticket| ("Accipiter-Session", ticket)));
        let request = Request {
            method,
            path: path.to_owned(),
            headers,
            body: body.map(Value::to_string),
        };
        send(self.ports.api, &request)
    }
}

/// The identity of the runner, which no case has.
fn runner() -> Identity {
    Identity {
        issuer: "company".to_owned(),
        subject: "conformance-runner".to_owned(),
        scopes: SCOPES.map(str::to_owned).to_vec(),
        roles: Vec::new(),
        attributes: BTreeMap::new(),
        token: TokenForm::default(),
    }
}

/// The text of the member `name` of `document`, if it is one.
fn text_at<'a>(document: &'a Value, name: &str) -> Option<&'a str> {
    document.get(name)?.as_str()
}

/// The JSON of `answer`, null when it has none.
fn document(answer: &Answer) -> Value {
    serde_json::from_slice(&answer.body).unwrap_or_default()
}
