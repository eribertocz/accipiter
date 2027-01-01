//! What the cases are checked against, read as data from the repository: the rules of
//! `spec/INDEX.md`, the codes of `spec/reference/error-codes.md` and the workspace version of
//! `Cargo.toml` (CFS-3.1, CFS-3.3, CFS-4.4).

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::path::{Path, PathBuf};

use crate::case::Registered;
use crate::version::Version;

/// The rules, the error codes and the version a run checks cases against.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Specification {
    rules: BTreeSet<String>,
    codes: BTreeMap<String, Option<Registered>>,
    version: Version,
}

/// The repository cannot be read as the runner needs it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SetupError {
    /// A file or a directory cannot be read.
    Unreadable(PathBuf),
    /// `Cargo.toml` has no `workspace.package.version` written `x.y.z`.
    WorkspaceVersion,
    /// `spec/INDEX.md` lists no rule.
    NoRules,
    /// `spec/reference/error-codes.md` lists no code.
    NoCodes,
}

impl fmt::Display for SetupError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Unreadable(path) => write!(formatter, "cannot read {}", path.display()),
            Self::WorkspaceVersion => {
                formatter.write_str("Cargo.toml: workspace.package.version is not a version x.y.z")
            }
            Self::NoRules => formatter.write_str("spec/INDEX.md: no rule found"),
            Self::NoCodes => formatter.write_str("spec/reference/error-codes.md: no code found"),
        }
    }
}

impl std::error::Error for SetupError {}

impl Specification {
    /// Read the specification of the repository at `root`, with the workspace version of its
    /// `Cargo.toml`.
    ///
    /// # Errors
    ///
    /// A [`SetupError`] if a file cannot be read or holds no rule, no code or no version.
    pub fn load(root: &Path) -> Result<Self, SetupError> {
        let version = workspace_version(&read(&root.join("Cargo.toml"))?)?;
        Self::load_with_version(root, version)
    }

    /// Read the rules and codes of the specification at `root`, with a given version.
    ///
    /// # Errors
    ///
    /// A [`SetupError`] if a file cannot be read or holds no rule or no code.
    pub fn load_with_version(root: &Path, version: Version) -> Result<Self, SetupError> {
        let rules = index_rules(&read(&root.join("spec").join("INDEX.md"))?);
        let codes = registry_codes(&read(
            &root.join("spec").join("reference").join("error-codes.md"),
        )?);
        if rules.is_empty() {
            return Err(SetupError::NoRules);
        }
        if codes.is_empty() {
            return Err(SetupError::NoCodes);
        }
        Ok(Self {
            rules,
            codes,
            version,
        })
    }

    /// Whether `rule` is a rule of the specification.
    #[must_use]
    pub fn has_rule(&self, rule: &str) -> bool {
        self.rules.contains(rule)
    }

    /// What the registry states of `code`, or `None` when it is not a code that a client can
    /// receive.
    #[must_use]
    pub fn registered(&self, code: &str) -> Option<&Registered> {
        self.codes.get(code)?.as_ref()
    }

    /// The version in progress: that of the workspace.
    #[must_use]
    pub const fn version(&self) -> Version {
        self.version
    }
}

fn read(path: &Path) -> Result<String, SetupError> {
    std::fs::read_to_string(path).map_err(|_| SetupError::Unreadable(path.to_path_buf()))
}

fn workspace_version(manifest: &str) -> Result<Version, SetupError> {
    let table: toml::Table = manifest.parse().map_err(|_| SetupError::WorkspaceVersion)?;
    table
        .get("workspace")
        .and_then(|workspace| workspace.get("package"))
        .and_then(|package| package.get("version"))
        .and_then(toml::Value::as_str)
        .and_then(Version::parse)
        .ok_or(SetupError::WorkspaceVersion)
}

/// The rules of the table under `## Rules`: its third column, separated by commas.
fn index_rules(index: &str) -> BTreeSet<String> {
    index
        .lines()
        .skip_while(|line| line.trim() != "## Rules")
        .skip(1)
        .take_while(|line| !line.starts_with("## "))
        .filter_map(|line| line.strip_prefix('|'))
        .filter_map(|row| row.split('|').nth(2))
        .flat_map(|cell| cell.split(','))
        .map(str::trim)
        .filter(|rule| is_rule_identifier(rule))
        .map(str::to_owned)
        .collect()
}

/// The codes of the registry: the first column of each row, between backticks, with what the
/// second states of its class.
fn registry_codes(registry: &str) -> BTreeMap<String, Option<Registered>> {
    registry
        .lines()
        .filter_map(|line| line.strip_prefix("| `"))
        .filter_map(|rest| rest.split_once('`'))
        .filter(|(code, _)| code.starts_with("ACC_"))
        .map(|(code, rest)| {
            let class = rest.split('|').nth(1).unwrap_or_default();
            (code.to_owned(), registered(class.trim()))
        })
        .collect()
}

/// What the cell `class` states: a class between backticks, with an HTTP status between
/// parentheses when it is another than that of the class, or the HTTP status of its class
/// (ERR-3.1, ERR-3.5). `None` for a code that no client receives.
fn registered(class: &str) -> Option<Registered> {
    let of = |class: &str, http_status| {
        Some(Registered {
            class: class.to_owned(),
            http_status,
        })
    };
    if let Some((name, rest)) = class
        .strip_prefix('`')
        .and_then(|rest| rest.split_once('`'))
    {
        let status = rest.trim().strip_prefix('(');
        let status = status.and_then(|rest| rest.split(')').next()?.parse().ok());
        return of(name, status);
    }
    match class.get(..3) {
        Some("401") => of("unauthenticated", None),
        Some("403") => of("forbidden", None),
        Some("429") => of("rate_limited", None),
        _ => None,
    }
}

/// Whether `text` is written as a rule identifier: `ABC-1.2`, with an optional letter suffix.
fn is_rule_identifier(text: &str) -> bool {
    let Some((prefix, number)) = text.split_once('-') else {
        return false;
    };
    let Some((section, rule)) = number.split_once('.') else {
        return false;
    };
    let rule = rule
        .strip_suffix(|letter: char| letter.is_ascii_lowercase())
        .unwrap_or(rule);
    !prefix.is_empty()
        && prefix.bytes().all(|byte| byte.is_ascii_uppercase())
        && [section, rule]
            .iter()
            .all(|part| !part.is_empty() && part.bytes().all(|byte| byte.is_ascii_digit()))
}

#[cfg(test)]
mod tests {
    use super::{index_rules, registered, registry_codes, workspace_version};
    use crate::version::Version;

    #[test]
    fn cfs_4_1_rules_are_read_from_the_rules_table_only() {
        let index = "## Files\n\n| a | ENG-1 One, ENG-2 Two | x |\n\n## Rules\n\n\
                     | Prefix and section | File | Rules |\n|---|---|---|\n\
                     | ADM-2 | [`a.md`](a.md) | ADM-2.1, ADM-2.4a |\n";
        let rules: Vec<String> = index_rules(index).into_iter().collect();
        assert_eq!(rules, ["ADM-2.1", "ADM-2.4a"]);
    }

    #[test]
    fn cfs_3_3_codes_are_read_from_the_first_column() {
        let registry = "| Code | Class |\n|---|---|\n| `ACC_INTERNAL` | `internal` |\n";
        assert!(registry_codes(registry).contains_key("ACC_INTERNAL"));
        assert_eq!(registry_codes(registry).len(), 1);
    }

    #[test]
    fn cfs_3_3_the_class_and_the_status_of_a_code_are_read_from_the_registry() {
        let of = |class: &str| registered(class).map(|found| (found.class, found.http_status));
        assert_eq!(of("`gone`"), Some(("gone".to_owned(), None)));
        let not_allowed = ("invalid_request".to_owned(), Some(405));
        assert_eq!(of("`invalid_request` (405)"), Some(not_allowed));
        let unauthenticated = Some(("unauthenticated".to_owned(), None));
        assert_eq!(of("401, without `error`"), unauthenticated);
        assert_eq!(of("401 `invalid_token`"), unauthenticated);
        assert_eq!(of("None: it is an event"), None);
        assert_eq!(of("Does not start"), None);
    }

    #[test]
    fn cfs_4_4_workspace_version_is_read_from_the_manifest() {
        let manifest = "[workspace.package]\nversion = \"0.3.0\"\n";
        assert_eq!(workspace_version(manifest).ok(), Version::parse("0.3.0"));
        assert!(workspace_version("[workspace]\n").is_err());
    }
}
