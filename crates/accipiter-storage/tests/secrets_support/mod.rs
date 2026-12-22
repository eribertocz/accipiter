//! What the tests of the secrets share: invented secrets, private directories and files, and the
//! errors of OPS-4.1 and OPS-4.1a.

#![allow(dead_code, reason = "each test file uses a part of this module")]

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};

use accipiter_contracts::codes::StartupCode;
use accipiter_storage::secrets::{SecretError, SecretReader, SecretReference};

/// The Ed25519 private key of RFC 8410, section 10.3.
pub const SIGNING_KEY: &str = "-----BEGIN PRIVATE KEY-----\n\
MC4CAQAwBQYDK2VwBCIEINTuctv5E1hK1bbY8fdp+K06/nwoy/HU++CXqI9EdVhC\n\
-----END PRIVATE KEY-----";

/// Its public key, from the same section of RFC 8410.
pub const SIGNING_PUBLIC_KEY: [u8; 32] = [
    0x19, 0xbf, 0x44, 0x09, 0x69, 0x84, 0xcd, 0xfe, 0x85, 0x41, 0xba, 0xc1, 0x67, 0xdc, 0x3b, 0x96,
    0xc8, 0x50, 0x86, 0xaa, 0x30, 0xb6, 0xb6, 0xcb, 0x0c, 0x5c, 0x38, 0xad, 0x70, 0x31, 0x66, 0xe1,
];

/// The bytes 0 to 31 in base64url without padding.
pub const ENCRYPTION_KEY: &str = "AAECAwQFBgcICQoLDA0ODxAREhMUFRYXGBkaGxwdHh8";

pub const ACCESS_KEY_ID: &str = "invented-access-key-id";
pub const SECRET_ACCESS_KEY: &str = "invented-secret-access-key";
pub const PASSWORD: &str = "invented password 7";

/// A new, empty secrets directory that only its owner can read.
pub fn directory(test: &str) -> PathBuf {
    static NEXT: AtomicUsize = AtomicUsize::new(0);
    let number = NEXT.fetch_add(1, Ordering::Relaxed);
    let path = std::env::temp_dir().join(format!(
        "accipiter-secrets-{}-{number}-{test}",
        std::process::id()
    ));
    if path.exists() {
        fs::remove_dir_all(&path).unwrap();
    }
    fs::create_dir(&path).unwrap();
    restrict(&path, true);
    path
}

#[cfg(unix)]
pub fn set_mode(path: &Path, mode: u32) {
    use std::os::unix::fs::PermissionsExt;
    fs::set_permissions(path, fs::Permissions::from_mode(mode)).unwrap();
}

#[cfg(unix)]
pub fn restrict(path: &Path, is_directory: bool) {
    set_mode(path, if is_directory { 0o700 } else { 0o600 });
}

/// The security identifier of `SYSTEM`.
#[cfg(windows)]
pub const SYSTEM: &str = "*S-1-5-18";
/// The security identifier of `Administrators`.
#[cfg(windows)]
pub const ADMINISTRATORS: &str = "*S-1-5-32-544";
/// The security identifier of `Everyone`.
#[cfg(windows)]
pub const EVERYONE: &str = "*S-1-1-0";
/// The security identifier of `Users`.
#[cfg(windows)]
pub const USERS: &str = "*S-1-5-32-545";

/// Runs `icacls` on `path` with `arguments`, which builds the access control lists of the tests.
#[cfg(windows)]
pub fn icacls(path: &Path, arguments: &[&str]) {
    let output = std::process::Command::new("icacls")
        .arg(path)
        .args(arguments)
        .output()
        .unwrap();
    assert!(output.status.success(), "icacls {arguments:?}: {output:?}");
}

/// The account that runs the tests, as `domain\\user`.
#[cfg(windows)]
pub fn current_user() -> String {
    let output = std::process::Command::new("whoami").output().unwrap();
    assert!(output.status.success(), "{output:?}");
    String::from_utf8(output.stdout).unwrap().trim().to_owned()
}

/// Makes the account that runs the tests the owner of `path`, and grants full control to it,
/// `SYSTEM` and `Administrators` only, inherited by the entries of a directory.
#[cfg(windows)]
pub fn restrict(path: &Path, is_directory: bool) {
    let user = current_user();
    icacls(path, &["/setowner", &user]);
    let inheritance = if is_directory { "(OI)(CI)" } else { "" };
    let grants: Vec<String> = [user.as_str(), SYSTEM, ADMINISTRATORS]
        .iter()
        .map(|identifier| format!("{identifier}:{inheritance}F"))
        .collect();
    let mut arguments = vec!["/inheritance:r", "/grant:r"];
    arguments.extend(grants.iter().map(String::as_str));
    icacls(path, &arguments);
}

/// Grants read access on `path` to `identifier`, on top of its restricted list.
#[cfg(windows)]
pub fn grant_read(path: &Path, identifier: &str) {
    icacls(path, &["/grant", &format!("{identifier}:R")]);
}

pub fn write(directory: &Path, name: &str, content: &str) {
    let path = directory.join(name);
    fs::write(&path, content).unwrap();
    restrict(&path, false);
}

pub fn name(text: &str) -> SecretReference {
    SecretReference::named(text).unwrap()
}

/// A directory holding one file `name` with `content`, opened.
pub fn open_with(test: &str, file: &str, content: &str) -> SecretReader {
    let path = directory(test);
    write(&path, file, content);
    SecretReader::open(&path).unwrap()
}

pub fn assert_invalid(error: &SecretError, secret: &str) {
    assert_eq!(error.code(), StartupCode::OpsSecretInvalid);
    assert_eq!(error.code().text(), "ACC_OPS_SECRET_INVALID");
    assert!(error.to_string().contains(secret), "{error}");
}

pub fn assert_permissions(error: &SecretError, path: &Path) {
    assert_eq!(error.code(), StartupCode::OpsSecretsPermissions);
    assert_eq!(error.code().text(), "ACC_OPS_SECRETS_PERMISSIONS");
    assert!(
        error.to_string().contains(&path.display().to_string()),
        "{error}"
    );
}
