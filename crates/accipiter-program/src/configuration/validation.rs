//! Validation of one parsed configuration file against the schema (ADM-2.2, ADM-2.3, ADM-2.9).

use toml::{Table, Value};

use super::key_path::KeyPath;
use super::problem::Problem;
use super::schema::{SECRET_PREFIX, Schema, SecretUse, Shape, TableShape};

/// A problem found at a key of a file.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Finding {
    /// Where the problem is.
    pub key: KeyPath,
    /// What the problem is.
    pub problem: Problem,
}

/// The result of validating one file.
#[derive(Default)]
pub struct Validation {
    /// The problems of the file, in the order found.
    pub findings: Vec<Finding>,
    /// Every known key the file defines with a value that is not a table, outside lists; used to
    /// find keys defined in more than one file (ADM-2.10).
    pub defined: Vec<KeyPath>,
}

/// Validate the root table of a file against the schema.
pub fn validate(table: &Table, schema: &Schema) -> Validation {
    let mut validation = Validation::default();
    validation.check_table(table, schema.root(), &KeyPath::default(), true);
    validation
}

/// Whether a string is a secret reference `secret:<name>` (ADM-2.2).
fn is_secret_reference(text: &str) -> bool {
    text.starts_with(SECRET_PREFIX)
}

impl Validation {
    fn report(&mut self, key: &KeyPath, problem: Problem) {
        self.findings.push(Finding {
            key: key.clone(),
            problem,
        });
    }

    fn check_table(&mut self, table: &Table, shape: &TableShape, path: &KeyPath, top_level: bool) {
        for (key, value) in table {
            let key_path = path.key(key);
            let Some(key_shape) = shape.get(key) else {
                self.report(&key_path, Problem::UnknownKey);
                continue;
            };
            if top_level && !matches!(value, Value::Table(_)) {
                self.defined.push(key_path.clone());
            }
            self.check_value(value, key_shape, &key_path, top_level);
        }
    }

    fn check_named_keys(&mut self, table: &Table, entry: &Shape, path: &KeyPath, top_level: bool) {
        for (key, value) in table {
            let key_path = path.key(key);
            if top_level && !matches!(value, Value::Table(_)) {
                self.defined.push(key_path.clone());
            }
            self.check_value(value, entry, &key_path, top_level);
        }
    }

    fn check_value(&mut self, value: &Value, shape: &Shape, path: &KeyPath, top_level: bool) {
        match (shape, value) {
            (Shape::Text(secret), Value::String(text)) => {
                match (secret, is_secret_reference(text)) {
                    (SecretUse::Required, false) => {
                        self.report(path, Problem::SecretReferenceRequired);
                    }
                    (SecretUse::NotAllowed, true) => {
                        self.report(path, Problem::SecretReferenceNotAllowed);
                    }
                    _ => {}
                }
            }
            (Shape::Integer, Value::Integer(_))
            | (Shape::Float, Value::Float(_))
            | (Shape::Boolean, Value::Boolean(_)) => {}
            (Shape::List(element), Value::Array(items)) => {
                for (index, item) in items.iter().enumerate() {
                    self.check_value(item, element, &path.index(index), false);
                }
            }
            (Shape::Table(table_shape), Value::Table(table)) => {
                self.check_table(table, table_shape, path, top_level);
            }
            (Shape::NamedKeys(entry), Value::Table(table)) => {
                self.check_named_keys(table, entry, path, top_level);
            }
            _ => self.report(path, Problem::WrongType(shape.kind())),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::configuration::schema::derive;

    fn findings(reference: &str, file: &str) -> Vec<(String, Problem)> {
        let schema = derive(&format!("```toml\n{reference}```\n")).schema;
        let table: Table = file.parse().expect("the test file is TOML");
        validate(&table, &schema)
            .findings
            .into_iter()
            .map(|finding| (finding.key.text(), finding.problem))
            .collect()
    }

    #[test]
    fn adm_2_3_unknown_keys_are_reported_once_at_their_top() {
        let found = findings("[a]\nx = 1\n", "[a]\ny = 1\n[b.c]\nd = 1\n");
        assert_eq!(
            found,
            vec![
                ("a.y".to_owned(), Problem::UnknownKey),
                ("b".to_owned(), Problem::UnknownKey)
            ]
        );
    }

    #[test]
    fn adm_2_9_types_are_checked_in_lists_and_tables() {
        let found = findings(
            "n = 1\nl = [true]\n[t]\n",
            "n = 1.0\nl = [true, 2]\nt = 3\n",
        );
        assert_eq!(
            found,
            vec![
                (
                    "l[1]".to_owned(),
                    Problem::WrongType(super::super::schema::ValueKind::Boolean)
                ),
                (
                    "n".to_owned(),
                    Problem::WrongType(super::super::schema::ValueKind::Integer)
                ),
                (
                    "t".to_owned(),
                    Problem::WrongType(super::super::schema::ValueKind::Table)
                ),
            ]
        );
    }

    #[test]
    fn adm_2_2_secret_references_are_required_and_refused() {
        let found = findings(
            "key = \"secret:k\"\nplain = \"p\"\nlist = [\"x\"]\n",
            "key = \"value\"\nplain = \"secret:p\"\nlist = [\"secret:x\"]\n",
        );
        assert_eq!(
            found,
            vec![
                ("key".to_owned(), Problem::SecretReferenceRequired),
                ("list[0]".to_owned(), Problem::SecretReferenceNotAllowed),
                ("plain".to_owned(), Problem::SecretReferenceNotAllowed),
            ]
        );
    }

    #[test]
    fn adm_2_10_defined_keys_are_the_values_outside_lists() {
        let schema = derive("```toml\n[a]\nx = 1\n[[l]]\ny = 1\n```\n").schema;
        let table: Table = "[a]\nx = 1\n[[l]]\ny = 2\n".parse().expect("TOML");
        let defined: Vec<String> = validate(&table, &schema)
            .defined
            .iter()
            .map(KeyPath::text)
            .collect();
        assert_eq!(defined, vec!["a.x".to_owned(), "l".to_owned()]);
    }
}
