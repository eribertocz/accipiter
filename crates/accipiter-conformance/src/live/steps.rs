//! One case through one door, from empty stores to the end of the replica (CFS-3).

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};

use serde_json::{Map, Value};

use super::actions::alter;
use super::administration::Administration;
use super::catalog::MergusCatalog;
use super::configuration::{Ports, configuration};
use super::doors::{Reply, audience, call};
use super::identity::identity;
use super::installation::Installation;
use super::issuer::Issuers;
use super::listener::{Answering, Listener};
use super::process::{Process, free_port};
use super::time::InjectedClock;
use crate::case::{Action, Audit, Call, Case, Door, Service, Step, Work};
use crate::check::{FINGERPRINT, audit, differences, identical, present};
use crate::failure::Failure;
use crate::select::{Variables, payloads, replaced, selected};

/// The shortest text of a result that the audit log is searched for: a shorter one may be part of
/// another word.
const SHORTEST_VALUE: usize = 4;

/// The start of every SQL text that the compiler delivers.
const SQL: &str = "SELECT ";

/// What a step answered that every door must answer (CFS-3.8).
#[derive(Debug, Clone, PartialEq)]
pub struct Seen {
    /// The step.
    pub step: String,
    /// `ok` or the code of the error.
    pub status: String,
    /// The rows of the result, if it has them.
    pub rows: Option<Value>,
    /// The fingerprint of the result, if it has one.
    pub fingerprint: Option<Value>,
}

/// What ran through one door.
#[derive(Debug, Default)]
pub struct Ran {
    /// What was not as the case expects, each line with its step.
    pub failures: Vec<String>,
    /// What every call answered.
    pub seen: Vec<Seen>,
}

/// The texts that appear nowhere in what a step leaves behind.
struct Watched {
    step: String,
    absent: Vec<String>,
    token: Vec<String>,
}

/// A replica and what surrounds it. The process is the first member, so that it ends before its
/// directory is removed.
pub struct Run<'a> {
    process: Process,
    installation: Installation,
    case: &'a Case,
    fixtures: &'a Path,
    door: Door,
    ports: Ports,
    clock: InjectedClock,
    issuers: Issuers,
    catalog: MergusCatalog,
    telemetry: Arc<Mutex<Vec<u8>>>,
    receiver: Listener,
    variables: Variables,
    replies: BTreeMap<String, Reply>,
    watched: Vec<Watched>,
    ran: Ran,
}

impl<'a> Run<'a> {
    /// Starts the replica of `case`, with its configuration, its data and its model, in the new
    /// directory `root`.
    ///
    /// # Errors
    ///
    /// [`Failure`] when something of it does not start.
    pub fn start(
        program: &Path,
        fixtures: &'a Path,
        root: PathBuf,
        case: &'a Case,
        door: Door,
    ) -> Result<Self, Failure> {
        let installation = Installation::new(root)?;
        let root = installation.root();
        let issuers = Issuers::start()?;
        let clock = InjectedClock::at(case.clock, root.join("clock"))?;
        let catalog = MergusCatalog::create(fixtures, case.data.as_deref(), &root.join("gold"))?;
        let telemetry = Arc::new(Mutex::new(Vec::new()));
        let receiver = Listener::start(received_in(&telemetry))?;
        let ports = Ports {
            api: free_port()?,
            mcp: free_port()?,
        };
        let addresses = issuers.addresses();
        let port = receiver.port();
        let text = configuration(fixtures, &case.config, root, ports, port, addresses)?;
        let file = installation.configure(&text)?;
        let process = Process::start(program, root, &file, clock.file())?;
        let run = Self {
            process,
            installation,
            case,
            fixtures,
            door,
            ports,
            clock,
            issuers,
            catalog,
            telemetry,
            receiver,
            variables: Variables::new(),
            replies: BTreeMap::new(),
            watched: Vec::new(),
            ran: Ran::default(),
        };
        if let Some(model) = &case.model {
            run.activate(model)?;
        }
        Ok(run)
    }

    /// Runs every step, in order, and then ends the replica.
    #[must_use]
    pub fn finish(mut self) -> Ran {
        for step in &self.case.steps {
            let done = match &step.work {
                Work::Call(asked) => self.call(step, asked),
                Work::Action(action) => self.act(action).map(|()| Vec::new()),
            };
            let found = done.unwrap_or_else(|failure| vec![failure.to_string()]);
            let found = found
                .into_iter()
                .map(|found| format!("{}: {found}", step.id));
            self.ran.failures.extend(found);
        }
        if let Err(failure) = self.process.stop() {
            self.ran.failures.push(failure.to_string());
        }
        self.receiver.stop();
        self.look_for_absent();
        self.ran
    }

    /// Calls the function of `step` and returns how the answer differs from what it expects.
    fn call(&mut self, step: &Step, asked: &Call) -> Result<Vec<String>, Failure> {
        let token = self.token(asked.identity.as_deref())?;
        let arguments = Value::Object(asked.arguments.clone());
        let arguments = match replaced(&arguments, &self.variables) {
            Ok(Value::Object(arguments)) => arguments,
            Ok(_) => Map::new(),
            Err(name) => return Err(unsaved(&name)),
        };
        let function = asked.function;
        let reply = call(
            self.door,
            self.ports,
            function,
            &arguments,
            token.as_deref(),
        )?;
        let expect = &asked.expect;
        let mut found = differences(expect, &reply, &self.variables);
        if let Some(other) = &expect.identical_to {
            found.extend(match self.replies.get(other) {
                Some(reply_of_other) => identical(&reply, reply_of_other, other),
                None => vec![format!("identical_to: `{other}` has no answer")],
            });
        }
        if let Some(expected) = &expect.audit {
            found.extend(self.audit(expected, &reply, &arguments, token.as_deref())?);
        }
        let absent = self.absent(&expect.absent)?;
        found.extend(held_by(&reply, &absent));
        for (name, path) in &expect.save {
            match selected(&reply.document, path) {
                Some(value) => drop(self.variables.insert(name.clone(), value)),
                None => found.push(format!("save: the answer has nothing at {path}")),
            }
        }
        self.watched.push(Watched {
            step: step.id.clone(),
            absent,
            token: token.into_iter().collect(),
        });
        self.ran.seen.push(seen(&step.id, &reply));
        self.replies.insert(step.id.clone(), reply);
        Ok(found)
    }

    /// The token of the identity `name` for the door of the run, issued now.
    fn token(&self, name: Option<&str>) -> Result<Option<String>, Failure> {
        let Some(name) = name else {
            return Ok(None);
        };
        let identity = identity(self.fixtures, name)?;
        let audience = audience(self.door, self.ports);
        let now = self.clock.seconds();
        self.issuers.token(&identity, &audience, now).map(Some)
    }

    /// How the audit records of the request of `reply` differ from `expected`, and what they hold
    /// that the audit log never holds (AUD-1.4).
    fn audit(
        &self,
        expected: &Audit,
        reply: &Reply,
        arguments: &Map<String, Value>,
        token: Option<&str>,
    ) -> Result<Vec<String>, Failure> {
        let request = reply.request_id();
        let request = request.ok_or_else(|| Failure::new("read its records", "it has no id"))?;
        let records = self
            .administration()
            .records_of(request, expected.records)?;
        let mut forbidden = vec![(SQL.to_owned(), "the SQL")];
        forbidden.extend(token.map(|token| (token.to_owned(), "the access token")));
        for ticket in [arguments.get("session"), reply.document.get("ticket")] {
            let ticket = ticket.and_then(Value::as_str);
            forbidden.extend(ticket.map(|ticket| (ticket.to_owned(), "the session ticket")));
        }
        let secrets = self.installation.secret_texts();
        forbidden.extend(secrets.map(|secret| (secret, "a secret")));
        let values = texts_of(&reply.document).into_iter();
        forbidden.extend(values.map(|value| (value, "a value of the result")));
        let mut found = audit::differences(expected, &records);
        found.extend(audit::held(&records, &forbidden));
        Ok(found)
    }

    /// The texts of `absent` with their variables.
    fn absent(&self, absent: &[String]) -> Result<Vec<String>, Failure> {
        let absent = absent.iter().map(|text| {
            let text = replaced(&Value::String(text.clone()), &self.variables);
            match text.map_err(|name| unsaved(&name))? {
                Value::String(text) => Ok(text),
                value => Ok(value.to_string()),
            }
        });
        absent.collect()
    }

    /// Looks for what each step says is absent, and for its access token, which never appears
    /// (IDN-1.7), in the technical log and the telemetry of the whole run, once both are complete.
    fn look_for_absent(&mut self) {
        let log = self.process.log();
        let telemetry = self
            .telemetry
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        let places: [(&str, &[u8]); 2] = [
            ("the technical log", log.as_bytes()),
            ("the telemetry", &telemetry),
        ];
        for watched in &self.watched {
            for (place, content) in places {
                let mut found = present(&watched.absent, place, content);
                if !present(&watched.token, place, content).is_empty() {
                    found.push(format!("absent: {place} holds the access token"));
                }
                let found = found.into_iter();
                let found = found.map(|found| format!("{}: {found}", watched.step));
                self.ran.failures.extend(found);
            }
        }
    }

    /// Does `action`, and waits until the replica took note of it.
    fn act(&mut self, action: &Action) -> Result<(), Failure> {
        match action {
            Action::PublishManifest { manifest } => {
                let manifest = self.manifest(manifest)?;
                self.catalog.publish(&manifest, self.clock.now())?;
                self.administration().wait_for_publication(&manifest)
            }
            Action::WithdrawManifest { manifest } => {
                let manifest = self.manifest(manifest)?;
                self.catalog.withdraw(&manifest)?;
                self.administration().wait_for_withdrawal(&manifest)
            }
            Action::AdvanceClock { seconds } => {
                self.clock.advance(*seconds)?;
                self.administration().wait_after_advance()
            }
            Action::ActivateModel { model } => self.activate(model),
            Action::StopService(Service::IdentityProvider) => {
                self.issuers.stop();
                Ok(())
            }
            Action::StartService(Service::IdentityProvider) => self.issuers.resume(),
            Action::KillWorker => self.process.kill_workers(),
            Action::AlterObject {
                place,
                under,
                from,
                to,
            } => alter(&self.installation.root().join(place), under, from, to),
        }
    }

    /// The manifest that `text` names, with its variables.
    fn manifest(&self, text: &str) -> Result<String, Failure> {
        let mut manifests = self.absent(&[text.to_owned()])?;
        Ok(manifests.pop().unwrap_or_default())
    }

    /// Activates the model `name` of the fixtures.
    fn activate(&self, name: &str) -> Result<(), Failure> {
        let file = self.fixtures.join("models").join(name).join("model.yaml");
        let text = fs::read_to_string(file)
            .map_err(|error| Failure::new(format!("read the model `{name}`"), error))?;
        self.administration().activate(&text)
    }

    fn administration(&self) -> Administration<'_> {
        Administration {
            ports: self.ports,
            issuers: &self.issuers,
            clock: &self.clock,
        }
    }
}

/// What keeps every request of the telemetry in `telemetry`.
fn received_in(telemetry: &Arc<Mutex<Vec<u8>>>) -> Answering {
    let telemetry = Arc::clone(telemetry);
    Arc::new(move |_, body| {
        let mut received = telemetry.lock().unwrap_or_else(PoisonError::into_inner);
        received.extend_from_slice(body);
        "{}".to_owned()
    })
}

/// Where the texts `absent` appear in `reply`, whose signed documents are read too.
fn held_by(reply: &Reply, absent: &[String]) -> Vec<String> {
    let headers = format!("{:?}", reply.answer.headers);
    let payloads = Value::Array(payloads(&reply.document)).to_string();
    let places = [
        ("the headers", headers.as_bytes()),
        ("the answer", &reply.answer.body),
        ("a signed document", payloads.as_bytes()),
    ];
    let found = places.into_iter();
    found
        .flat_map(|(place, content)| present(absent, place, content))
        .collect()
}

/// What every door must answer in the place of `reply`, the answer to `step`.
fn seen(step: &str, reply: &Reply) -> Seen {
    let status = reply.error.as_ref().map(|(code, _)| code.clone());
    Seen {
        step: step.to_owned(),
        status: status.unwrap_or_else(|| "ok".to_owned()),
        rows: reply.document.get("rows").cloned(),
        fingerprint: selected(&reply.document, FINGERPRINT),
    }
}

/// The texts of the rows of `document` that are long enough to be searched for.
fn texts_of(document: &Value) -> Vec<String> {
    let rows = document.get("rows").and_then(Value::as_array);
    let rows = rows.into_iter().flatten().filter_map(Value::as_array);
    let texts = rows.flatten().filter_map(Value::as_str);
    let texts = texts.filter(|text| text.len() >= SHORTEST_VALUE);
    texts.map(str::to_owned).collect()
}

fn unsaved(name: &str) -> Failure {
    Failure::new("write the step", format!("no step saved `{name}`"))
}
