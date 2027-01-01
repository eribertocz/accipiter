//! What every check of the format uses: the problems, the known keys, the texts and the fixtures.

use std::path::Path;

use toml::Table;

use super::Problem;

pub(super) fn problem(field: impl Into<String>, message: impl Into<String>) -> Problem {
    Problem {
        field: field.into(),
        message: message.into(),
    }
}

/// The full name of the key `name` of the table at `place`, which is empty for the case itself.
pub(super) fn at(place: &str, name: &str) -> String {
    if place.is_empty() {
        name.to_owned()
    } else {
        format!("{place}.{name}")
    }
}

/// Every key of `table`, the one at `place`, is one of `keys`.
pub(super) fn known(table: &Table, place: &str, keys: &[&str], problems: &mut Vec<Problem>) {
    for name in table.keys().filter(|name| !keys.contains(&name.as_str())) {
        problems.push(problem(at(place, name), "unknown key"));
    }
}

/// The string at `field`, or a problem if it is missing or not a string.
pub(super) fn text<'a>(
    table: &'a Table,
    field: &str,
    problems: &mut Vec<Problem>,
) -> Option<&'a str> {
    text_at(table, "", field, problems)
}

/// The string at the key `name` of the table at `place`, or a problem if it is missing or not a
/// string.
pub(super) fn text_at<'a>(
    table: &'a Table,
    place: &str,
    name: &str,
    problems: &mut Vec<Problem>,
) -> Option<&'a str> {
    if !table.contains_key(name) {
        problems.push(problem(at(place, name), "missing"));
    }
    optional_text(table, place, name, problems)
}

/// The string at the key `name` of the table at `place`, if there is one; a problem if it is not
/// a string.
pub(super) fn optional_text<'a>(
    table: &'a Table,
    place: &str,
    name: &str,
    problems: &mut Vec<Problem>,
) -> Option<&'a str> {
    let value = table.get(name)?.as_str();
    if value.is_none() {
        problems.push(problem(at(place, name), "not a string"));
    }
    value
}

/// The name at the optional key `field` of the case, which names a fixture that exists in the
/// directory `kind` of `fixtures`.
pub(super) fn fixture(
    table: &Table,
    field: &str,
    kind: &str,
    fixtures: &Path,
    problems: &mut Vec<Problem>,
) -> Option<String> {
    let name = optional_text(table, "", field, problems)?;
    fixture_named(name, field, kind, fixtures, problems)
}

/// `name`, which `field` gives, when the directory `kind` of `fixtures` has a fixture of that
/// name: a directory for a model or a data set, and a file for the others (CFS-2).
pub(super) fn fixture_named(
    name: &str,
    field: &str,
    kind: &str,
    fixtures: &Path,
    problems: &mut Vec<Problem>,
) -> Option<String> {
    let extension = match kind {
        "configs" => ".toml",
        "identities" => ".json",
        _ => "",
    };
    let path = fixtures.join(kind).join(format!("{name}{extension}"));
    let exists = if extension.is_empty() {
        path.is_dir()
    } else {
        path.is_file()
    };
    if is_plain(name) && exists {
        return Some(name.to_owned());
    }
    problems.push(problem(
        field,
        format!("no fixture conformance/fixtures/{kind}/{name}{extension}"),
    ));
    None
}

/// Whether `name` is the name of one file, never a path to another directory.
pub(super) fn is_plain(name: &str) -> bool {
    !name.is_empty() && !name.starts_with('.') && !name.contains(['/', '\\'])
}
