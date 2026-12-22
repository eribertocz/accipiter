//! The files of a configuration as one table, and the file that defines each key (ADM-2.9,
//! ADM-2.10).

use toml::{Table, Value};

use super::defaults;
use super::problem::Problem;
use super::report::Line;

/// A problem of the whole configuration, at a dotted key such as `identity.issuers[0].id`.
pub type Found = (String, Problem);

/// The files of a configuration, merged into one table.
///
/// The schema already refused a key defined in more than one file, so merging only joins the
/// tables the files share.
pub struct Merged {
    files: Vec<Table>,
    table: Table,
}

impl Merged {
    /// Merges `files`, in the order given.
    pub fn new(files: Vec<Table>) -> Self {
        let mut table = Table::new();
        for file in &files {
            join(&mut table, file);
        }
        Self { files, table }
    }

    /// Adds its default to every absent key that has one (ADM-10.12), and returns the choices of
    /// the company that took theirs. The files stay as they are: a problem names the file that
    /// defines its key.
    pub fn take_defaults(&mut self) -> Vec<String> {
        defaults::apply(&mut self.table)
    }

    /// The merged table.
    pub fn table(&self) -> &Table {
        &self.table
    }

    /// The lines of `found`, each naming the file that defines its key (ADM-2.9). A missing
    /// key is reported on the file that defines its nearest table, and on the first file when
    /// none does.
    pub fn lines(&self, found: Vec<Found>) -> Vec<Line> {
        found
            .into_iter()
            .map(|(key, problem)| Line {
                file: Some(self.file_of(&key)),
                key: Some(key),
                problem,
            })
            .collect()
    }

    /// The position of the file that defines the longest part of `key`.
    fn file_of(&self, key: &str) -> usize {
        let segments = segments(key);
        let mut best = (0, 0);
        for (index, file) in self.files.iter().enumerate() {
            let depth = depth(file, &segments);
            if depth > best.1 {
                best = (index, depth);
            }
        }
        best.0
    }
}

/// Adds the keys of `file` to `table`, joining the tables both hold.
fn join(table: &mut Table, file: &Table) {
    for (key, value) in file {
        match (table.get_mut(key), value) {
            (Some(Value::Table(existing)), Value::Table(added)) => join(existing, added),
            (Some(_), _) => {}
            (None, _) => {
                table.insert(key.clone(), value.clone());
            }
        }
    }
}

/// One step of a dotted key.
enum Segment<'a> {
    Key(&'a str),
    Index(usize),
}

/// The steps of a dotted key with indexes in brackets. The keys it reads are bare TOML keys.
fn segments(key: &str) -> Vec<Segment<'_>> {
    let mut segments = Vec::new();
    for part in key.split('.') {
        let mut pieces = part.split('[');
        segments.extend(pieces.next().map(Segment::Key));
        for index in pieces {
            let number = index.trim_end_matches(']').parse().unwrap_or(usize::MAX);
            segments.push(Segment::Index(number));
        }
    }
    segments
}

/// How many steps of `segments` the table `file` holds.
fn depth(file: &Table, segments: &[Segment<'_>]) -> usize {
    let mut found = 0;
    let mut current: Option<&Value> = None;
    for segment in segments {
        let next = match (current, segment) {
            (None, Segment::Key(key)) => file.get(*key),
            (Some(Value::Table(table)), Segment::Key(key)) => table.get(*key),
            (Some(Value::Array(items)), Segment::Index(index)) => items.get(*index),
            _ => None,
        };
        let Some(next) = next else {
            break;
        };
        found += 1;
        current = Some(next);
    }
    found
}

#[cfg(test)]
mod tests {
    use super::*;

    fn table(text: &str) -> Table {
        text.parse().unwrap()
    }

    #[test]
    fn adm_2_9b_a_problem_names_the_file_that_defines_its_key() {
        let merged = Merged::new(vec![
            table("environment = \"production\"\n"),
            table("[identity]\nresource = \"r\"\n[[identity.issuers]]\nid = \"a\"\n"),
            table("[identity]\ndev_issuer = true\n"),
        ]);
        assert_eq!(merged.file_of("environment"), 0);
        assert_eq!(merged.file_of("identity.issuers[0].id"), 1);
        assert_eq!(merged.file_of("identity.issuers[0].lane"), 1);
        assert_eq!(merged.file_of("identity.dev_issuer"), 2);
        assert_eq!(merged.file_of("doors.api.listen"), 0);
        assert_eq!(
            merged.table()["identity"]["dev_issuer"].as_bool(),
            Some(true)
        );
        assert!(merged.table()["identity"].get("resource").is_some());
    }
}
