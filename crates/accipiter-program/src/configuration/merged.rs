//! The files of a configuration as one table, and the file that defines each key (ADM-2.9,
//! ADM-2.10).

use toml::{Table, Value};

use super::defaults;
use super::positions::{Positions, ReadFile};
use super::problem::Problem;
use super::report::Line;

/// A problem of the whole configuration, at a dotted key such as `identity.issuers[0].id`.
pub type Found = (String, Problem);

/// The files of a configuration, merged into one table.
///
/// The schema already refused a key defined in more than one file, so merging only joins the
/// tables the files share.
pub struct Merged {
    files: Vec<Positions>,
    table: Table,
}

impl Merged {
    /// Merges `files`, in the order given.
    pub fn new(files: Vec<ReadFile>) -> Self {
        let mut table = Table::new();
        for file in &files {
            join(&mut table, &file.table);
        }
        let files = files.into_iter().map(|file| file.positions).collect();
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

    /// The lines of `found`, each naming the file that defines its key (ADM-2.9) and where it is
    /// written (ADM-2.11a). A missing key is reported on the file that defines its nearest
    /// table, and on the first file when none does; it has no line.
    pub fn lines(&self, found: Vec<Found>) -> Vec<Line> {
        found
            .into_iter()
            .map(|(key, problem)| {
                let file = self.file_of(&key);
                Line {
                    file: Some(file),
                    at: self.files.get(file).and_then(|file| file.line(&key)),
                    key: Some(key),
                    problem,
                }
            })
            .collect()
    }

    /// The position of the file that defines the longest part of `key`.
    fn file_of(&self, key: &str) -> usize {
        let defines = |part: &str| self.files.iter().position(|file| file.line(part).is_some());
        let mut part = key;
        loop {
            if let Some(file) = defines(part) {
                return file;
            }
            // The table or the list that holds the last step. A dot inside a quoted key only
            // gives a part that no file defines.
            let Some(end) = part.rfind(['.', '[']) else {
                return 0;
            };
            part = part.split_at(end).0;
        }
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

#[cfg(test)]
mod tests {
    use super::super::positions::parse;
    use super::*;

    fn file(text: &str) -> ReadFile {
        parse(text.as_bytes()).unwrap()
    }

    #[test]
    fn adm_2_9b_a_problem_names_the_file_that_defines_its_key() {
        let merged = Merged::new(vec![
            file("environment = \"production\"\n"),
            file("[identity]\nresource = \"r\"\n[[identity.issuers]]\nid = \"a\"\n"),
            file("[identity]\ndev_issuer = true\n"),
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
