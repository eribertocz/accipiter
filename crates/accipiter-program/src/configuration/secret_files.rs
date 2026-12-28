//! The secrets of a configuration: `secret:<name>`, a file of the secrets directory (ADM-2.2),
//! or `{ file = "<absolute path>" }`, the file itself (ADM-10.5).
//!
//! Once a file of the configuration is valid, each `{ file = … }` is replaced by its path, so
//! that a secret is one string everywhere after: `secret:<name>` or an absolute path. The schema
//! already refused any other string at the key of a secret.

use std::path::Path;

use accipiter_contracts::codes::StartupCode;
use accipiter_http::{TlsError, TlsIdentity};
use accipiter_storage::secrets::{SecretError, SecretReader, SecretReference};
use toml::{Table, Value};

use super::door::{DoorDeclaration, TlsDeclaration};
use super::form::table_at;
use super::key_path::KeyPath;
use super::merged::Found;
use super::positions::{Positions, ReadFile};
use super::problem::Problem;
use super::schema::{SECRET_PREFIX, Shape, TableShape};

/// The one member of the table that names the file of a secret (ADM-10.5).
pub const FILE: &str = "file";

/// The keys of the private key of each door, not read when TLS ends before it (API-2.2, MCP-2.1).
const API_PRIVATE_KEY: &str = "doors.api.tls.private_key";
const MCP_PRIVATE_KEY: &str = "doors.mcp.tls.private_key";

/// A secret named by the path of its file.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SecretFile {
    /// The position of the configuration file that names it.
    pub file: usize,
    /// The dotted key of the secret.
    pub key: String,
    /// The line of the file where the key is written.
    pub line: Option<usize>,
    reference: SecretReference,
}

/// What the file of a secret holds, by its use (OPS-4.1a).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Content {
    SigningKey,
    EncryptionKey,
    S3Credentials,
    TlsPrivateKey,
    Certificate,
    Line,
}

impl Content {
    /// The content of the secret at the dotted key `key`, or `None` for a key whose use is not
    /// known here.
    fn of(key: &str) -> Option<Self> {
        let name = key.rsplit('.').next()?;
        Some(match name {
            "signing_key" | "seal_signing_key" => Self::SigningKey,
            "sealed_key" | "encryption_key" | "owner_digest_key" => Self::EncryptionKey,
            "credentials" if !key.starts_with("executors.") => Self::S3Credentials,
            "private_key" => Self::TlsPrivateKey,
            "certificate" => Self::Certificate,
            "credentials" | "password" | "client_secret" | "authorization" => Self::Line,
            _ => return None,
        })
    }

    /// Reads the file of `reference` as this content.
    fn read(self, secrets: &SecretReader, reference: &SecretReference) -> Result<(), SecretError> {
        match self {
            Self::SigningKey => secrets.signing_key(reference).map(drop),
            Self::EncryptionKey => secrets.encryption_key(reference).map(drop),
            Self::S3Credentials => secrets.s3_credentials(reference).map(drop),
            Self::TlsPrivateKey => secrets.tls_private_key(reference).map(drop),
            Self::Certificate => secrets.certificate(reference).map(drop),
            Self::Line => secrets.password(reference).map(drop),
        }
    }
}

/// The secret a valid value names: `secret:<name>`, or the absolute path of its file.
pub fn secret_reference(text: &str) -> Option<SecretReference> {
    match text.strip_prefix(SECRET_PREFIX) {
        Some(name) => SecretReference::named(name),
        None => SecretReference::file(text),
    }
}

/// Replaces every `{ file = "<path>" }` of `file`, the valid configuration file at the position
/// `index`, by its path, and answers every secret named by the path of its file.
pub fn take_files(file: &mut ReadFile, root: &TableShape, index: usize) -> Vec<SecretFile> {
    let mut taken = Taken {
        file: index,
        positions: &file.positions,
        found: Vec::new(),
    };
    taken.table(&mut file.table, root, &KeyPath::default());
    taken.found
}

/// The secrets found while the paths of their files are taken.
struct Taken<'a> {
    file: usize,
    positions: &'a Positions,
    found: Vec<SecretFile>,
}

impl Taken<'_> {
    fn table(&mut self, table: &mut Table, shape: &TableShape, path: &KeyPath) {
        for (key, value) in table.iter_mut() {
            if let Some(shape) = shape.get(key) {
                self.value(value, shape, &path.key(key));
            }
        }
    }

    fn value(&mut self, value: &mut Value, shape: &Shape, path: &KeyPath) {
        match (shape, value) {
            (Shape::Text(secret), value) if secret.is_secret() => {
                if let Some(file) = value.get(FILE).and_then(Value::as_str) {
                    *value = Value::String(file.to_owned());
                }
                if let Some(reference) = value.as_str().and_then(SecretReference::file) {
                    let key = path.text();
                    self.found.push(SecretFile {
                        file: self.file,
                        line: self.positions.line(&key),
                        key,
                        reference,
                    });
                }
            }
            (Shape::Table(shape), Value::Table(table)) => self.table(table, shape, path),
            (Shape::NamedKeys(shape), Value::Table(table)) => {
                for (key, value) in table.iter_mut() {
                    self.value(value, shape, &path.key(key));
                }
            }
            (Shape::List(shape), Value::Array(items)) => {
                for (index, item) in items.iter_mut().enumerate() {
                    self.value(item, shape, &path.index(index));
                }
            }
            _ => {}
        }
    }
}

/// `secrets.directory`, `required` when a key of `table` uses `secret:<name>` (ADM-10.5).
pub fn directory_findings(table: &Table, found: &mut Vec<Found>) {
    let declared =
        table_at(table, "secrets").is_some_and(|secrets| secrets.contains_key("directory"));
    if !declared && table.values().any(names_a_secret) {
        found.push(("secrets.directory".to_owned(), Problem::Required));
    }
}

/// Whether `value` holds a `secret:<name>`: the schema admits one only at the key of a secret.
fn names_a_secret(value: &Value) -> bool {
    match value {
        Value::String(text) => text.starts_with(SECRET_PREFIX),
        Value::Array(items) => items.iter().any(names_a_secret),
        Value::Table(table) => table.values().any(names_a_secret),
        _ => false,
    }
}

/// Every one of `files` whose content is not that of its use or that another user may read, with
/// the code `serve` would stop with (ADM-10.5, OPS-4.1, OPS-4.1a). The private key of a door
/// that does not encrypt is not read, and one that does matches its certificate (API-2.2).
pub fn problems<'a>(
    files: &'a [SecretFile],
    door: &DoorDeclaration,
) -> Vec<(&'a SecretFile, StartupCode)> {
    let secrets = SecretReader::without_directory();
    files
        .iter()
        .filter_map(|file| Some((file, problem(file, &secrets, door)?)))
        .collect()
}

fn problem(
    file: &SecretFile,
    secrets: &SecretReader,
    door: &DoorDeclaration,
) -> Option<StartupCode> {
    if [API_PRIVATE_KEY, MCP_PRIVATE_KEY].contains(&file.key.as_str()) {
        let certificate = certificate(door, &file.key)?;
        return door_key_problem(&file.reference, secrets, certificate);
    }
    match Content::of(&file.key)?.read(secrets, &file.reference) {
        Ok(()) => None,
        Err(error) => Some(error.code()),
    }
}

/// The certificate of the door whose private key is at `key`, when the door encrypts.
fn certificate<'a>(door: &'a DoorDeclaration, key: &str) -> Option<&'a Path> {
    let DoorDeclaration::On(api) = door else {
        return None;
    };
    let tls = match &api.mcp {
        Some(mcp) if key == MCP_PRIVATE_KEY => &mcp.tls,
        _ if key == API_PRIVATE_KEY => &api.tls,
        _ => return None,
    };
    match tls {
        TlsDeclaration::Direct { certificate, .. } => Some(certificate.as_path()),
        TlsDeclaration::Upstream { .. } => None,
    }
}

/// The problem of the private key of a door that encrypts with `certificate`. A certificate that
/// cannot be used is not a problem of the key.
fn door_key_problem(
    reference: &SecretReference,
    secrets: &SecretReader,
    certificate: &Path,
) -> Option<StartupCode> {
    let key = match secrets.tls_private_key(reference) {
        Ok(key) => key,
        Err(error) => return Some(error.code()),
    };
    let chain = std::fs::read(certificate).ok()?;
    let identity = TlsIdentity::new(chain, key.pem().as_bytes().to_vec());
    match identity.check() {
        Err(TlsError::PrivateKey) => Some(StartupCode::OpsSecretInvalid),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::super::positions::parse;
    use super::*;
    use crate::configuration::schema::{derive, reference};

    /// The dotted key of every secret of `shape`, with `*` for a key the deployment names.
    fn secret_keys(shape: &Shape, path: &str, keys: &mut Vec<String>) {
        match shape {
            Shape::Text(secret) if secret.is_secret() => keys.push(path.to_owned()),
            Shape::Table(table) => table_keys(table, path, keys),
            Shape::NamedKeys(entry) => secret_keys(entry, &format!("{path}.name"), keys),
            Shape::List(element) => secret_keys(element, &format!("{path}[0]"), keys),
            _ => {}
        }
    }

    fn table_keys(table: &TableShape, path: &str, keys: &mut Vec<String>) {
        for (key, shape) in table.iter() {
            let path = if path.is_empty() {
                key.to_owned()
            } else {
                format!("{path}.{key}")
            };
            secret_keys(shape, &path, keys);
        }
    }

    #[test]
    fn adm_10_5_every_secret_of_the_reference_has_a_content() {
        let mut keys = Vec::new();
        table_keys(reference().schema.root(), "", &mut keys);
        assert!(keys.len() > 15, "{keys:?}");
        for key in keys {
            assert!(Content::of(&key).is_some(), "{key}");
        }
    }

    #[test]
    fn adm_10_5_a_file_is_replaced_by_its_path_and_listed_by_its_key() {
        let schema = derive("```toml\n[a]\nkey = \"secret:k\"\n[[l]]\nkey = \"secret:k\"\n```\n");
        let path = if cfg!(windows) { "C:/k" } else { "/k" };
        let text = format!(
            "[a]\nkey = {{ file = \"{path}\" }}\n[[l]]\nkey = \"secret:n\"\n[[l]]\nkey = {{ file = \"{path}\" }}\n"
        );
        let mut file = parse(text.as_bytes()).unwrap();
        let found = take_files(&mut file, schema.schema.root(), 3);
        let table = file.table;
        let keys: Vec<(usize, &str, Option<usize>)> = found
            .iter()
            .map(|file| (file.file, file.key.as_str(), file.line))
            .collect();
        assert_eq!(keys, [(3, "a.key", Some(2)), (3, "l[1].key", Some(6))]);
        assert_eq!(table["a"]["key"].as_str(), Some(path));
        assert_eq!(table["l"][0]["key"].as_str(), Some("secret:n"));
        assert_eq!(table["l"][1]["key"].as_str(), Some(path));
    }

    #[test]
    fn adm_10_5_the_secrets_directory_is_required_by_a_name_only() {
        let findings = |text: &str| {
            let mut found = Vec::new();
            directory_findings(&text.parse().unwrap(), &mut found);
            found
        };
        assert_eq!(findings("[a]\nkey = \"/run/key\"\n"), Vec::new());
        assert_eq!(
            findings("[[a]]\nkey = \"secret:k\"\n"),
            [("secrets.directory".to_owned(), Problem::Required)]
        );
        let declared = "[a]\nkey = \"secret:k\"\n[secrets]\ndirectory = \"/s\"\n";
        assert_eq!(findings(declared), Vec::new());
    }
}
