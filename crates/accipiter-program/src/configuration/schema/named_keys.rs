//! The tables whose keys the deployment names (ADM-2.9).
//!
//! `identity.issuers[].roles_map` and `identity.issuers[].attributes` accept any key with a string
//! value. In `executors.clickhouse.sources` and `executors.duckdb.sources`, any name is a source,
//! and each source follows the keys of the sources shown.

use super::{SchemaDefect, SecretUse, Shape, TableShape, merge_shapes};

/// One step of the path to a table, from the root.
#[derive(Clone, Copy)]
enum Step {
    /// A key of a table.
    Key(&'static str),
    /// The elements of a list.
    Element,
}

/// What the keys of a table that the deployment names accept.
#[derive(Clone, Copy)]
enum Entries {
    /// Any key, with a string value.
    Strings,
    /// Any key, with the shape of the entries shown.
    LikeShown,
}

/// The four tables of ADM-2.9.
const TABLES: [(&[Step], Entries); 4] = [
    (
        &[
            Step::Key("identity"),
            Step::Key("issuers"),
            Step::Element,
            Step::Key("roles_map"),
        ],
        Entries::Strings,
    ),
    (
        &[
            Step::Key("identity"),
            Step::Key("issuers"),
            Step::Element,
            Step::Key("attributes"),
        ],
        Entries::Strings,
    ),
    (
        &[
            Step::Key("executors"),
            Step::Key("clickhouse"),
            Step::Key("sources"),
        ],
        Entries::LikeShown,
    ),
    (
        &[
            Step::Key("executors"),
            Step::Key("duckdb"),
            Step::Key("sources"),
        ],
        Entries::LikeShown,
    ),
];

/// Turn the four tables of ADM-2.9 into tables whose keys the deployment names. A table the
/// reference does not show, or shows without an entry, is a defect.
pub(super) fn apply(root: &mut TableShape, defects: &mut Vec<SchemaDefect>) {
    for (steps, entries) in TABLES {
        let path = text(steps);
        let Some(shape) = find(root, steps) else {
            defects.push(SchemaDefect::NamedTableNotShown(path));
            continue;
        };
        let Shape::Table(table) = shape else {
            defects.push(SchemaDefect::NamedTableNotShown(path));
            continue;
        };
        let entry = match entries {
            Entries::Strings => Some(Shape::Text(SecretUse::NotAllowed)),
            Entries::LikeShown => merged_entries(std::mem::take(table), &path, defects),
        };
        match entry {
            Some(entry) => *shape = Shape::NamedKeys(Box::new(entry)),
            None => defects.push(SchemaDefect::NamedTableNotShown(path)),
        }
    }
}

fn merged_entries(table: TableShape, path: &str, defects: &mut Vec<SchemaDefect>) -> Option<Shape> {
    let mut merged: Option<Shape> = None;
    for (_, shape) in table.keys {
        match merged.as_mut() {
            None => merged = Some(shape),
            Some(current) => merge_shapes(current, shape, &format!("{path}.*"), defects),
        }
    }
    merged
}

fn find<'a>(root: &'a mut TableShape, steps: &[Step]) -> Option<&'a mut Shape> {
    let (Step::Key(first), rest) = steps.split_first()? else {
        return None;
    };
    let mut shape = root.keys.get_mut(*first)?;
    for step in rest {
        shape = match (step, shape) {
            (Step::Key(key), Shape::Table(table)) => table.keys.get_mut(*key)?,
            (Step::Element, Shape::List(element)) => element.as_mut(),
            _ => return None,
        };
    }
    Some(shape)
}

fn text(steps: &[Step]) -> String {
    let mut text = String::new();
    for step in steps {
        match step {
            Step::Key(key) => {
                if !text.is_empty() {
                    text.push('.');
                }
                text.push_str(key);
            }
            Step::Element => text.push_str("[]"),
        }
    }
    text
}
