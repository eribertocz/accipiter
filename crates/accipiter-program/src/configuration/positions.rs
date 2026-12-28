//! The line on which each key of a configuration file is written, as a report names it
//! (ADM-2.11a), and the reading of the file that finds them.

use std::collections::BTreeMap;
use std::path::Path;

use toml::Table;
use toml::de::{DeTable, DeValue, Error};

use super::key_path::KeyPath;
use super::problem::Problem;

/// A configuration file that is valid TOML.
#[derive(Debug, Default)]
pub struct ReadFile {
    /// Its keys.
    pub table: Table,
    /// Where each of them is written.
    pub positions: Positions,
}

/// Why a file has no keys, with the line where the reading stopped, if it is one of the file.
#[derive(Debug, PartialEq, Eq)]
pub struct Unreadable {
    /// The problem.
    pub problem: Problem,
    /// The line, from 1.
    pub line: Option<usize>,
}

/// The line, from 1, of each key and of each element of a list, by its dotted path.
#[derive(Debug, Default)]
pub struct Positions {
    lines: BTreeMap<String, usize>,
}

impl Positions {
    /// The line of the key at the dotted path `key`, or `None` when the file does not write it.
    pub fn line(&self, key: &str) -> Option<usize> {
        self.lines.get(key).copied()
    }
}

/// Reads and parses one file. Neither the content nor the message of the parser, which quotes it,
/// is kept (ERR-1.5).
///
/// # Errors
///
/// [`Unreadable`] when the file cannot be read or is not TOML.
pub fn read(path: &Path) -> Result<ReadFile, Unreadable> {
    let bytes = std::fs::read(path).map_err(|_| Unreadable {
        problem: Problem::CannotBeRead,
        line: None,
    })?;
    parse(&bytes)
}

/// The keys of a file that holds `bytes`.
///
/// # Errors
///
/// [`Unreadable`] when it is not TOML.
pub fn parse(bytes: &[u8]) -> Result<ReadFile, Unreadable> {
    let not_toml = |offset: Option<usize>| Unreadable {
        problem: Problem::NotValidToml,
        line: offset.map(|offset| line_at(bytes, offset)),
    };
    let stopped = |error: &Error| not_toml(error.span().map(|span| span.start));
    let text = std::str::from_utf8(bytes).map_err(|error| not_toml(Some(error.valid_up_to())))?;
    let written = DeTable::parse(text).map_err(|error| stopped(&error))?;
    // An integer that TOML admits and no value can hold stops only this second reading.
    let table = text.parse::<Table>().map_err(|error| stopped(&error))?;
    let mut finder = Finder {
        bytes,
        positions: Positions::default(),
    };
    finder.table(written.get_ref(), &KeyPath::default());
    Ok(ReadFile {
        table,
        positions: finder.positions,
    })
}

/// The line, from 1, of the byte at `offset` of `bytes`.
fn line_at(bytes: &[u8], offset: usize) -> usize {
    let before = bytes.iter().take(offset);
    before.filter(|byte| **byte == b'\n').count() + 1
}

/// The positions found so far in the file that holds `bytes`.
struct Finder<'a> {
    bytes: &'a [u8],
    positions: Positions,
}

impl Finder<'_> {
    fn table(&mut self, table: &DeTable<'_>, path: &KeyPath) {
        for (key, value) in table {
            let path = path.key(key.get_ref());
            self.found(&path, key.span().start);
            self.value(value.get_ref(), &path);
        }
    }

    fn value(&mut self, value: &DeValue<'_>, path: &KeyPath) {
        if let Some(table) = value.as_table() {
            self.table(table, path);
        }
        for (index, element) in value.as_array().into_iter().flatten().enumerate() {
            let path = path.index(index);
            self.found(&path, element.span().start);
            self.value(element.get_ref(), &path);
        }
    }

    fn found(&mut self, path: &KeyPath, offset: usize) {
        let line = line_at(self.bytes, offset);
        self.positions.lines.insert(path.text(), line);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn stopped_at(bytes: &[u8]) -> Option<usize> {
        let unreadable = parse(bytes).unwrap_err();
        assert_eq!(unreadable.problem, Problem::NotValidToml);
        unreadable.line
    }

    #[test]
    fn adm_2_11a_each_key_has_the_line_where_it_is_written() {
        let text = "# a comment\nenvironment = \"test\"\n\n[identity]\nresource = \"r\"\r\n\
                    [[identity.issuers]]\nid = \"a\"\n\n[[identity.issuers]]\nid = \"b\"\n\
                    max_scopes = [\n  \"x\",\n  \"y\",\n]\n[identity.issuers.roles_map]\n\
                    \"bi analyst\" = \"r\"\n[limits.lanes.agents]\nworkers = 1\n\
                    [receipts]\nsigning_key = { file = \"/k\" }\ndoors.api.enabled = true\n";
        let positions = parse(text.as_bytes()).unwrap().positions;
        for (key, line) in [
            ("environment", 2),
            ("identity", 4),
            ("identity.resource", 5),
            ("identity.issuers", 6),
            ("identity.issuers[0]", 6),
            ("identity.issuers[0].id", 7),
            ("identity.issuers[1]", 9),
            ("identity.issuers[1].id", 10),
            ("identity.issuers[1].max_scopes", 11),
            ("identity.issuers[1].max_scopes[1]", 13),
            ("identity.issuers[1].roles_map", 15),
            ("identity.issuers[1].roles_map.\"bi analyst\"", 16),
            ("limits", 17),
            ("limits.lanes.agents", 17),
            ("limits.lanes.agents.workers", 18),
            ("receipts.signing_key.file", 20),
            ("receipts.doors.api.enabled", 21),
        ] {
            assert_eq!(positions.line(key), Some(line), "{key}");
        }
        assert_eq!(positions.line("identity.issuers[0].issuer"), None);
        assert_eq!(positions.line("identity.issuers[2]"), None);
    }

    #[test]
    fn adm_2_11a_a_file_that_is_not_toml_has_the_line_where_its_reading_stopped() {
        assert_eq!(stopped_at(b"a = 1\nb = = 2\nc = 3\n"), Some(2));
        assert_eq!(stopped_at(b"a = 1\nb = 1\na = 2\n"), Some(3));
        assert_eq!(stopped_at(b"a = 1\nb = \"open\nc = 3\n"), Some(2));
        assert_eq!(stopped_at(b"a = 1\n\nb = \"\xff\"\n"), Some(3));
        assert_eq!(stopped_at(b"a = 1\nb = 99999999999999999999\n"), Some(2));
    }

    #[test]
    fn adm_2_11a_a_file_that_cannot_be_read_has_no_line() {
        let unreadable = Unreadable {
            problem: Problem::CannotBeRead,
            line: None,
        };
        let absent = Path::new("no-such-directory/accipiter.toml");
        assert_eq!(read(absent).unwrap_err(), unreadable);
    }
}
