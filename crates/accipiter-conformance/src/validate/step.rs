//! The checks of the steps (CFS-3.2): each one is a call or an action, with the keys of its kind.

use serde_json::Map;
use toml::{Table, Value};

use super::action::action;
use super::expect::expect;
use super::keys::{at, fixture_named, known, optional_text, problem};
use super::{Context, Problem};
use crate::case::{Call, Door, Doors, Step, Work};
use crate::discover::CaseFile;
use crate::functions::{Function, function};

/// The keys of a call.
const CALL_KEYS: [&str; 5] = ["id", "as", "call", "with", "expect"];
/// The keys of an action: it has no answer, so nothing is expected of one.
const ACTION_KEYS: [&str; 3] = ["id", "do", "with"];

/// What the steps of one case are checked against.
pub(super) struct Surroundings<'a> {
    pub(super) file: &'a CaseFile,
    pub(super) doors: Option<&'a Doors>,
    pub(super) context: Context<'a>,
}

/// The steps of the case `table`.
pub(super) fn steps(
    table: &Table,
    file: &CaseFile,
    doors: Option<&Doors>,
    context: Context<'_>,
    problems: &mut Vec<Problem>,
) -> Vec<Step> {
    let Some(Value::Array(values)) = table.get("steps") else {
        problems.push(problem("steps", "missing or not a list of tables"));
        return Vec::new();
    };
    if values.is_empty() {
        problems.push(problem("steps", "lists no step"));
    }
    let around = Surroundings {
        file,
        doors,
        context,
    };
    let mut steps: Vec<Step> = Vec::new();
    for (index, value) in values.iter().enumerate() {
        let place = format!("steps[{index}]");
        let Value::Table(table) = value else {
            problems.push(problem(place, "not a table"));
            continue;
        };
        let Some(step) = step(table, &place, &around, problems) else {
            continue;
        };
        refers_back(&step, &place, &steps, problems);
        steps.push(step);
    }
    steps
}

/// A step is a `call` or a `do` from the closed list, never both (CFS-3.2).
fn step(
    table: &Table,
    place: &str,
    around: &Surroundings<'_>,
    problems: &mut Vec<Problem>,
) -> Option<Step> {
    let id = optional_text(table, place, "id", problems).unwrap_or(place);
    let work = match (table.get("call"), table.get("do")) {
        (Some(_), Some(_)) => {
            problems.push(problem(place, "has both call and do"));
            None
        }
        (None, None) => {
            problems.push(problem(place, "has neither call nor do"));
            None
        }
        (Some(_), None) => {
            known(table, place, &CALL_KEYS, problems);
            call(table, place, around, problems).map(|call| Work::Call(Box::new(call)))
        }
        (None, Some(_)) => {
            known(table, place, &ACTION_KEYS, problems);
            action(table, place, around.context.fixtures, problems).map(Work::Action)
        }
    };
    Some(Step {
        id: id.to_owned(),
        work: work?,
    })
}

/// A call of a function that every door of the case has.
fn call(
    table: &Table,
    place: &str,
    around: &Surroundings<'_>,
    problems: &mut Vec<Problem>,
) -> Option<Call> {
    let expect = expect(table, place, around, problems);
    let arguments = arguments(table, place, problems);
    let identity = optional_text(table, place, "as", problems).and_then(|name| {
        let fixtures = around.context.fixtures;
        fixture_named(name, &at(place, "as"), "identities", fixtures, problems)
    });
    let name = optional_text(table, place, "call", problems)?;
    let field = at(place, "call");
    let Some(function) = function(name) else {
        let message = format!("`{name}` is not a function that the runner translates");
        problems.push(problem(field, message));
        return None;
    };
    if let Some(door) = door_without(function, around.doors) {
        let message = format!("the door {} has no function `{name}`", door.name());
        problems.push(problem(field, message));
    }
    Some(Call {
        function,
        identity,
        arguments,
        expect,
    })
}

/// The first of `doors` that does not have `function`.
fn door_without(function: &Function, doors: Option<&Doors>) -> Option<Door> {
    let doors = doors.map_or_else(Vec::new, Doors::listed);
    let is_missing = |door: &Door| *door == Door::Mcp && !function.is_tool;
    doors.into_iter().find(is_missing)
}

/// The arguments at `with`, none when it is absent.
fn arguments(
    table: &Table,
    place: &str,
    problems: &mut Vec<Problem>,
) -> Map<String, serde_json::Value> {
    let Some(with) = table.get("with") else {
        return Map::new();
    };
    if let Ok(serde_json::Value::Object(arguments)) = serde_json::to_value(with) {
        return arguments;
    }
    problems.push(problem(at(place, "with"), "not a table"));
    Map::new()
}

/// A step has an identifier of its own, and `identical_to` names a call before it, at which the
/// answers are compared.
fn refers_back(step: &Step, place: &str, earlier: &[Step], problems: &mut Vec<Problem>) {
    if earlier.iter().any(|before| before.id == step.id) {
        let message = format!("`{}` is the id of another step", step.id);
        problems.push(problem(at(place, "id"), message));
    }
    let Work::Call(call) = &step.work else {
        return;
    };
    let Some(other) = &call.expect.identical_to else {
        return;
    };
    let is_call = |before: &Step| before.id == *other && matches!(before.work, Work::Call(_));
    if !earlier.iter().any(is_call) {
        let field = at(place, "expect.identical_to");
        problems.push(problem(field, format!("no call before it is `{other}`")));
    }
}
