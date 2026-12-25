//! A replica of the injected failures (TST-2.11): the real program with its worker processes, over
//! the publication of the isolation model with enough rows for a query to last, the users that
//! load it without a pause, and the place where its metrics arrive.
//!
//! The parts are interrupted from outside the program, in ways that hold for any user, also for
//! one that reads every file whatever its permissions.

#![allow(dead_code, reason = "the part of a platform may be unused on another")]

pub mod interrupted;
pub mod load;
pub mod metrics;

use std::fs;
use std::path::Path;
use std::time::Duration;

use serde_json::{Value, json};

use crate::common::installation::{Installation, text_of};
use crate::common::issuer::LocalIssuer;
use crate::common::served::{Served, Stopwatch};
use crate::isolation_support::exchanges::{Answer, Call, send};
use crate::isolation_support::lake::{DATA_SOURCE, ISOLATION, publish_in};
use crate::isolation_support::{example, fixtures, model, question, worker_program};
use interrupted::{Interrupted, Unreachable};
use metrics::Metrics;

/// The worker processes of the replica.
pub const WORKERS: usize = 2;

/// The longest wait for a reaction, on a machine that does much more at once.
const PATIENCE: Duration = Duration::from_secs(90);

/// More orders of NORTH, all of amount 0, so that the total stays 150 and a query lasts.
const MORE_ORDERS: &str = "INSERT INTO gold.orders SELECT 1000 + n, 'NORTH', 0 FROM \
                           range(4000000) AS more(n);\n";

/// The total amount of the orders of NORTH, which every answer must hold.
const TOTAL: i64 = 150;

/// An installation over the publication of the test, not started.
pub struct Site {
    pub installation: Installation,
    pub metrics: Metrics,
    /// The issuer of the users: one of the test program, or that of development mode.
    pub issuer: Option<LocalIssuer>,
}

impl Site {
    /// The site of the test `name`, whose configuration ends with `more`; `None` when an upstream
    /// input is absent outside CI.
    pub fn new(name: &str, more: &str) -> Option<Self> {
        let example = fs::read(example()?).unwrap();
        worker_program()?;
        let mut installation = Installation::new(name);
        let catalog = installation.root().join("catalog");
        let data = fs::read_to_string(fixtures().join("data/isolation/data.sql")).unwrap();
        let data = format!("{data}\n{MORE_ORDERS}");
        publish_in(installation.root(), &catalog, &ISOLATION, &data, &example);
        let metrics = Metrics::listen();
        configure(&mut installation, &catalog, &metrics.address, more);
        Some(Self {
            installation,
            metrics,
            issuer: None,
        })
    }

    /// Changes the site to one computer without encryption (API-2.2a), whose users come from the
    /// issuer `users` of the test program, which outlives the replica, and which trusts the issuer
    /// `company` as well. It has no development mode, so its metrics are sent nowhere (OPS-5.1).
    pub fn on_one_computer(&mut self, users: LocalIssuer, company: &LocalIssuer) {
        let issuer = |id: &str, issuer: &LocalIssuer| {
            format!(
                "[[identity.issuers]]\nid = \"{id}\"\nissuer = \"{}\"\nroles_claim = \"roles\"\n\
                 roles_allow = [\"analyst\"]\nmax_scopes = [\"accipiter:query\", \
                 \"accipiter:admin\", \"accipiter:audit\", \"accipiter:operate\"]\n\
                 [identity.issuers.attributes]\nregion = \"region\"\n",
                issuer.address
            )
        };
        let identity = format!(
            "resource = \"{}\"\n{}{}",
            self.resource(),
            issuer("users", &users),
            issuer("company", company)
        );
        let telemetry = format!(
            "[telemetry]\notlp_endpoint = \"{}\"\n",
            self.metrics.address
        );
        let installation = &mut self.installation;
        installation.change("environment = \"development\"\n", "");
        let development = "resource = \"https://a.test.example\"\ndev_issuer = true\n";
        installation.change(development, &identity);
        installation.change(&telemetry, "");
        self.issuer = Some(users);
    }

    /// The address of the replica as the audience of a token on one computer.
    pub fn resource(&self) -> String {
        format!("http://localhost:{}", self.installation.address.port())
    }

    /// Starts the replica, with the model registered and active.
    pub fn start(&self) -> Served {
        let served = Served::start(&self.installation);
        let token = self.token("administrator", &["accipiter:admin"]);
        let post = |path: &str, body: Option<&str>| {
            let call = Call::new("POST", path, Some(&token));
            let answer = self.send(&match body {
                Some(body) => call.with_body(body),
                None => call,
            });
            assert!(
                (200..300).contains(&answer.status),
                "{path} {}",
                answer.text()
            );
            answer.json()
        };
        let model = String::from_utf8(model(&ISOLATION)).unwrap();
        let entry = post(
            "/v1/admin/models",
            Some(&json!({ "model": model }).to_string()),
        );
        let version = entry["version"].as_str().unwrap();
        post(&format!("/v1/admin/models/{version}/propose"), None);
        post(&format!("/v1/admin/models/{version}/activate"), None);
        served
    }

    /// The answer of the replica to `call`.
    pub fn send(&self, call: &Call<'_>) -> Answer {
        send(self.installation.address, call)
    }

    /// A token of `subject` with `scopes`, who reads the orders of NORTH.
    pub fn token(&self, subject: &str, scopes: &[&str]) -> String {
        if let Some(issuer) = &self.issuer {
            return issuer.token_of(subject, "NORTH", &self.resource(), &scopes.join(" "));
        }
        let body = json!({"subject": subject, "scopes": scopes, "roles": ["analyst"],
                          "attributes": {"region": "NORTH"}});
        let answer = self.send(&Call::new("POST", "/dev/token", None).with_body(&body.to_string()));
        assert_eq!(answer.status, 200, "{}", answer.text());
        answer.json()["access_token"].as_str().unwrap().to_owned()
    }

    /// The outcome of the question `number` of the user of `token`.
    pub fn ask(&self, token: &str, number: u32) -> Outcome {
        outcome(self.installation.address, token, number)
    }

    /// The status code of `GET /readyz`.
    pub fn ready(&self) -> u16 {
        self.send(&Call::new("GET", "/readyz", None)).status
    }

    /// How many requests the audit log says were rejected with `code` at the door (IDN-11.4: the
    /// client is not told which).
    pub fn rejected(&self, code: &str) -> usize {
        let token = self.token("auditor", &["accipiter:audit"]);
        let body =
            r#"{"from": "2000-01-01T00:00:00Z", "to": "2999-01-01T00:00:00Z", "limit": 100}"#;
        let answer =
            self.send(&Call::new("POST", "/v1/audit/search", Some(&token)).with_body(body));
        assert_eq!(answer.status, 200, "{}", answer.text());
        answer.text().matches(code).count()
    }

    /// The report of the integrity of the whole audit log (AUD-8.3).
    pub fn verified(&self) -> Value {
        let token = self.token("auditor", &["accipiter:audit"]);
        let body = r#"{"from": "2000-01-01T00:00:00Z", "to": "2999-01-01T00:00:00Z"}"#;
        let answer =
            self.send(&Call::new("POST", "/v1/audit/verify", Some(&token)).with_body(body));
        assert_eq!(answer.status, 200, "{}", answer.text());
        answer.json()
    }

    /// Interrupts the directory `name` of the replica until the returned value is restored.
    pub fn interrupt(&self, name: &str) -> Interrupted {
        let root = self.installation.root();
        Interrupted::new(root.join(name), root.join("away"))
    }

    /// Makes the data store unreachable until the returned value is restored.
    pub fn stop_store(&self) -> Unreachable {
        let root = self.installation.root();
        Unreachable::new(&root.join("lake/files"), &root.join("down"))
    }
}

/// How the replica answered a question: the right total, or the code of an error.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Outcome {
    /// 200 with the right total and a receipt.
    Served,
    /// An error, with its code.
    Refused(String),
    /// No whole answer: the process ended.
    Lost,
}

/// Asks the question `number` at `address`, each number another query, and checks its answer: an
/// interrupted part never gives another total (principle 4).
fn outcome(address: std::net::SocketAddr, token: &str, number: u32) -> Outcome {
    let body = question("total_amount", "json", "");
    let filter = format!(
        "\"query\": {{\"filter\": \"orders.order_id <> -{}\", ",
        number + 1
    );
    let body = body.replace("\"query\": {", &filter);
    let call = Call::new("POST", "/v1/query", Some(token)).with_body(&body);
    let Ok(answer) = std::panic::catch_unwind(|| send(address, &call)) else {
        return Outcome::Lost;
    };
    if answer.status != 200 {
        let code = answer.json()["code"]
            .as_str()
            .unwrap_or_default()
            .to_owned();
        return Outcome::Refused(code);
    }
    let result = answer.json();
    let total = &result["rows"][0][0];
    let total = total.as_i64().or_else(|| total.as_str()?.parse().ok());
    assert_eq!(total, Some(TOTAL), "{}", answer.text());
    assert!(result["receipt"].is_string(), "{}", answer.text());
    Outcome::Served
}

/// Changes the configuration of `installation` for the tests: its publication in `catalog`, its
/// metrics to `metrics`, two worker processes and room for the load.
fn configure(installation: &mut Installation, catalog: &Path, metrics: &str, more: &str) {
    let text = &installation.configuration;
    let (_, mergus) = text.split_once("\n[mergus]\n").unwrap();
    let (mergus, _) = mergus.split_once("[storage.durable]").unwrap();
    let mergus = format!("\n[mergus]\n{mergus}");
    let mergus_here = format!(
        "\n[mergus]\ncatalog_url = \"{}\"\nenvironment = \"prod\"\n\
         [executors.duckdb.sources.\"{DATA_SOURCE}\"]\n[telemetry]\notlp_endpoint = \"{metrics}\"\n",
        text_of(catalog)
    );
    installation.change(&mergus, &mergus_here);
    installation.change("workers = 4", &format!("workers = {WORKERS}"));
    installation.change("worker_memory = \"4GB\"", "worker_memory = \"512MB\"");
    installation.change("worker_threads = 4", "worker_threads = 1");
    installation.change("requests_per_minute = 120", "requests_per_minute = 10000");
    installation.configuration.push_str(more);
    installation.configure();
}

/// Waits until `happens`, and fails with `what` when it does not.
pub fn until(what: &str, mut happens: impl FnMut() -> bool) {
    let since = Stopwatch::start();
    while !happens() {
        assert!(since.elapsed() < PATIENCE, "it does not happen: {what}");
        std::thread::sleep(Duration::from_millis(50));
    }
}
