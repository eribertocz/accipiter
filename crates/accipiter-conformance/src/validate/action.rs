//! The checks of the actions of the test environment (CFS-3.2): each one has exactly its
//! arguments.

use std::path::Path;

use toml::{Table, Value};

use super::Problem;
use super::keys::{at, fixture_named, known, optional_text, problem, text_at};
use crate::case::{Action, Service};

/// The places of a replica that hold objects.
const PLACES: [&str; 3] = ["durable", "seals", "work"];

/// The action of the step `table`, which is at `place`.
pub(super) fn action(
    table: &Table,
    place: &str,
    fixtures: &Path,
    problems: &mut Vec<Problem>,
) -> Option<Action> {
    let name = optional_text(table, place, "do", problems)?;
    let empty = Table::new();
    let with = match table.get("with") {
        None => &empty,
        Some(Value::Table(with)) => with,
        Some(_) => {
            problems.push(problem(at(place, "with"), "not a table"));
            return None;
        }
    };
    let mut asked = Asked {
        with,
        place: at(place, "with"),
        problems,
    };
    match name {
        "publish_manifest" => {
            let manifest = asked.only("manifest")?;
            Some(Action::PublishManifest { manifest })
        }
        "withdraw_manifest" => {
            let manifest = asked.only("manifest")?;
            Some(Action::WithdrawManifest { manifest })
        }
        "advance_clock" => asked.seconds(),
        "activate_model" => {
            let model = asked.only("model")?;
            let field = at(&asked.place, "model");
            let model = fixture_named(&model, &field, "models", fixtures, asked.problems)?;
            Some(Action::ActivateModel { model })
        }
        "stop_service" => asked.service().map(Action::StopService),
        "start_service" => asked.service().map(Action::StartService),
        "kill_worker" => {
            asked.known(&[]);
            Some(Action::KillWorker)
        }
        "alter_object" => asked.alteration(),
        _ => {
            let message = format!("`{name}` is not an environment action of CFS-3.2");
            problems.push(problem(at(place, "do"), message));
            None
        }
    }
}

/// The arguments of one action.
struct Asked<'a> {
    with: &'a Table,
    place: String,
    problems: &'a mut Vec<Problem>,
}

impl Asked<'_> {
    fn known(&mut self, keys: &[&str]) {
        known(self.with, &self.place, keys, self.problems);
    }

    fn text(&mut self, name: &str) -> Option<String> {
        text_at(self.with, &self.place, name, self.problems).map(str::to_owned)
    }

    /// The one argument, `name`.
    fn only(&mut self, name: &str) -> Option<String> {
        self.known(&[name]);
        self.text(name)
    }

    fn refuse(&mut self, name: &str, message: &str) {
        let field = at(&self.place, name);
        self.problems.push(problem(field, message));
    }

    fn seconds(&mut self) -> Option<Action> {
        self.known(&["seconds"]);
        let seconds = self.with.get("seconds").and_then(Value::as_integer);
        let seconds = seconds.and_then(|seconds| u32::try_from(seconds).ok());
        if seconds.is_none() {
            self.refuse("seconds", "missing or not a whole number of seconds");
        }
        seconds.map(|seconds| Action::AdvanceClock { seconds })
    }

    fn service(&mut self) -> Option<Service> {
        let name = self.only("service")?;
        if name == "identity_provider" {
            return Some(Service::IdentityProvider);
        }
        self.refuse("service", &format!("`{name}` is not a test service"));
        None
    }

    fn alteration(&mut self) -> Option<Action> {
        self.known(&["place", "under", "from", "to"]);
        let place = self.text("place")?;
        let (under, from, to) = (self.text("under")?, self.text("from")?, self.text("to")?);
        if !PLACES.contains(&place.as_str()) {
            self.refuse("place", "neither durable, seals nor work");
            return None;
        }
        if from.is_empty() {
            self.refuse("from", "empty");
            return None;
        }
        Some(Action::AlterObject {
            place,
            under,
            from,
            to,
        })
    }
}
