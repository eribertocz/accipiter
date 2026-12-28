//! `[[receipts.revoked]]` in the report of `accipiter check` (RCP-4.6a, RCP-4.6b; test case 17 of
//! `user-receipt.md`): an entry is read, a malformed one is `value not allowed`, and an entry that
//! revokes the key of `receipts.signing_key` is reported on `receipts.revoked` and stops the start.

#![cfg(test)]

mod common;

use std::path::Path;

use accipiter_receipt::ReceiptKey;
use common::{
    BUSINESS_TIME_ZONE, GENERAL_LIMITS, MERGUS_CATALOG, SECRETS_DIRECTORY, STARTUP_TABLES, Scratch,
    messages_of, run_in, without_lines,
};

const INVALID: &str = "ACC_ADM_CONFIG_INVALID\n";

/// A valid configuration of identity and the API door.
const BASE: &str = "environment = \"test\"\n\n[identity]\nresource = \"https://a.test.example\"\n\n\
                    [doors.api]\nenabled = true\nlisten = \"127.0.0.1:8443\"\n\n\
                    [doors.api.tls]\nmode = \"upstream\"\n";

/// The Ed25519 private key of RFC 8410, section 10.3: the receipt key of the configuration.
const RECEIPT_KEY: &str = "-----BEGIN PRIVATE KEY-----\n\
MC4CAQAwBQYDK2VwBCIEINTuctv5E1hK1bbY8fdp+K06/nwoy/HU++CXqI9EdVhC\n\
-----END PRIVATE KEY-----\n";

/// A key that is not the receipt key.
const OTHER_KID: &str = "0rTZBDqhT6IkJuPAvTL7Ac0Nh7oQYXV0c1b8u0mDF2w";

/// The `kid` of [`RECEIPT_KEY`] (RCP-4.3), from the same key in PKCS#8 DER.
fn receipt_kid() -> String {
    let der = [
        0x30, 0x2e, 0x02, 0x01, 0x00, 0x30, 0x05, 0x06, 0x03, 0x2b, 0x65, 0x70, 0x04, 0x22, 0x04,
        0x20, 0xd4, 0xee, 0x72, 0xdb, 0xf9, 0x13, 0x58, 0x4a, 0xd5, 0xb6, 0xd8, 0xf1, 0xf7, 0x69,
        0xf8, 0xad, 0x3a, 0xfe, 0x7c, 0x28, 0xcb, 0xf1, 0xd4, 0xfb, 0xe0, 0x97, 0xa8, 0x8f, 0x44,
        0x75, 0x58, 0x42,
    ];
    ReceiptKey::from_pkcs8(&der).unwrap().kid().to_owned()
}

#[cfg(unix)]
fn restrict(path: &Path, mode: u32) {
    use std::os::unix::fs::PermissionsExt;
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(mode)).unwrap();
}

#[cfg(not(unix))]
fn restrict(_path: &Path, _mode: u32) {}

/// The output of `accipiter <command>` over a configuration whose secrets directory holds the
/// receipt key, with `revoked` at its end.
fn report(command: &str, name: &str, revoked: &str) -> (String, i32) {
    let scratch = Scratch::new(name);
    let secrets = scratch.path().join("secrets");
    std::fs::create_dir_all(&secrets).unwrap();
    let key = secrets.join("accipiter_receipt_key");
    std::fs::write(&key, RECEIPT_KEY).unwrap();
    restrict(&key, 0o600);
    restrict(&secrets, 0o700);
    scratch.write(
        "accipiter.toml",
        &format!(
            "{BUSINESS_TIME_ZONE}{BASE}{GENERAL_LIMITS}{MERGUS_CATALOG}{SECRETS_DIRECTORY}\
             {STARTUP_TABLES}{revoked}"
        ),
    );
    let result = run_in(scratch.path(), &[command, "--config", "accipiter.toml"]);
    (without_lines(&result.stdout), result.status)
}

fn entry(kid: &str, from: &str) -> String {
    format!("\n[[receipts.revoked]]\nkid = \"{kid}\"\nfrom = \"{from}\"\n")
}

#[test]
fn rcp_4_6a_a_revocation_of_another_key_is_valid() {
    let (stdout, status) = report(
        "check",
        "revoked-other",
        &entry(OTHER_KID, "2026-12-24T09:00:00Z"),
    );
    assert_eq!((stdout.as_str(), status), ("ok\n", 0));
}

#[test]
fn rcp_4_6b_test_case_17_revoking_the_signing_key_is_reported_and_stops_the_start() {
    let revoked = entry(&receipt_kid(), "2026-12-24T09:00:00Z");
    let expected =
        format!("accipiter.toml: receipts.revoked: revokes the signing key (RCP-4.6b)\n{INVALID}");
    let (stdout, status) = report("check", "revoked-signing-check", &revoked);
    assert_eq!((stdout.as_str(), status), (expected.as_str(), 1));
    let (stdout, status) = report("serve", "revoked-signing-serve", &revoked);
    let stdout = messages_of(&stdout);
    assert_eq!((stdout.as_str(), status), (expected.as_str(), 1));
    assert!(!stdout.contains(&receipt_kid()));
}

#[test]
fn rcp_4_6b_repeated_and_malformed_entries_are_not_allowed() {
    let revoked = entry(OTHER_KID, "2026-12-24T09:00:00Z")
        + &entry(OTHER_KID, "2026-12-25T09:00:00Z")
        + &entry("not-a-thumbprint", "tomorrow");
    let (stdout, status) = report("check", "revoked-malformed", &revoked);
    assert_eq!(
        stdout,
        format!(
            "accipiter.toml: receipts.revoked[1].kid: value not allowed (ADM-2.3)\n\
             accipiter.toml: receipts.revoked[2].from: value not allowed (ADM-2.3)\n\
             accipiter.toml: receipts.revoked[2].kid: value not allowed (ADM-2.3)\n{INVALID}"
        )
    );
    assert_eq!(status, 1);
}
