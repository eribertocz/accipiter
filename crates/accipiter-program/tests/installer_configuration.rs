//! What an installer writes in the configuration, checked by the real `accipiter check`: secrets
//! as files, keys as hexadecimal digits, the address and the port of the door apart, and places as
//! paths (ADM-10.5 to ADM-10.8). No output holds the content of a secret file.

#[cfg(test)]
mod common;

use accipiter_receipt::ReceiptKey;
use accipiter_storage::secrets::{SecretReader, SecretReference};
use common::installation::{
    Installation, MASTER_KEY, RECEIPT_SEED, SEAL_SEED, SESSION_SEED, text_of,
};

const CHECK: [&str; 3] = ["check", "--config", "accipiter.toml"];

/// The report of the one problem `message` of `rule` on `key`.
#[cfg(test)]
fn problem(key: &str, message: &str, rule: &str) -> String {
    format!("accipiter.toml: {key}: {message} ({rule})\nACC_ADM_CONFIG_INVALID\n")
}

/// What `check` answers for `installation`, once no line of it holds a content of a secret.
#[cfg(test)]
fn check(installation: &Installation) -> String {
    let result = installation.run(&CHECK);
    assert_eq!(result.stderr, "");
    for content in [RECEIPT_SEED, SESSION_SEED, SEAL_SEED, MASTER_KEY] {
        assert!(!result.stdout.contains(content), "{}", result.stdout);
    }
    assert!(!result.stdout.contains("invented"), "{}", result.stdout);
    let expected = i32::from(result.stdout != "ok\n");
    assert_eq!(result.status, expected, "{}", result.stdout);
    common::without_lines(&result.stdout)
}

#[test]
fn adm_10_5_every_secret_may_be_a_file_without_a_secrets_directory() {
    let mut installation = Installation::new("secret-files");
    assert_eq!(check(&installation), "ok\n");
    let file = format!(
        "{{ file = \"{}\" }}",
        text_of(&installation.secret_file("receipt"))
    );
    installation.change(&file, "\"secret:accipiter_receipt_key\"");
    assert_eq!(
        check(&installation),
        problem("secrets.directory", "required", "ADM-2.9")
    );
}

#[test]
fn adm_10_5_rcp_4_6b_a_revocation_is_compared_with_a_signing_key_in_a_file() {
    let mut installation = Installation::new("secret-revoked");
    let file = SecretReference::file(&text_of(&installation.secret_file("receipt")))
        .expect("the path is absolute");
    let signing_key = SecretReader::without_directory()
        .signing_key(&file)
        .expect("the key is read");
    let key = ReceiptKey::from_pkcs8(signing_key.pkcs8()).expect("it signs receipts");
    let revoked = format!(
        "[[receipts.revoked]]\nkid = \"{}\"\nfrom = \"2026-12-24T09:00:00Z\"\n",
        key.kid()
    );
    installation.configuration.push_str(&revoked);
    installation.configure();
    assert_eq!(
        check(&installation),
        problem("receipts.revoked", "revokes the signing key", "RCP-4.6b")
    );
}

#[test]
fn adm_10_5_a_relative_file_is_not_allowed() {
    let mut installation = Installation::new("secret-relative");
    let file = text_of(&installation.secret_file("receipt"));
    installation.change(&file, "files/receipt");
    let expected = problem("receipts.signing_key.file", "value not allowed", "ADM-2.3");
    assert_eq!(check(&installation), expected);
}

#[cfg(unix)]
#[test]
fn adm_10_5_a_file_readable_by_others_is_reported_with_its_code() {
    let installation = Installation::new("secret-readable");
    common::restrict(&installation.secret_file("receipt"), 0o644);
    let expected = problem(
        "receipts.signing_key",
        "ACC_OPS_SECRETS_PERMISSIONS",
        "OPS-4.1",
    );
    assert_eq!(check(&installation), expected);
}

#[test]
fn adm_10_5_a_content_of_another_use_is_reported_with_its_code() {
    let installation = Installation::new("secret-other-use");
    installation.write_secret("master", "invented password\n");
    let expected = problem("audit.sealed_key", "ACC_OPS_SECRET_INVALID", "OPS-4.1a");
    assert_eq!(check(&installation), expected);
}

#[test]
fn adm_10_7_the_address_and_the_port_replace_listen() {
    let mut installation = Installation::new("listen-pair");
    let address = installation.address;
    let port = format!("listen_port = {}\n", address.port());
    let listen = format!("listen = \"{address}\"\n");
    installation.change(&port, &format!("{listen}{port}"));
    let expected = problem("doors.api.listen", "value not allowed", "ADM-2.3");
    assert_eq!(check(&installation), expected);
    installation.change(&format!("{listen}{port}"), "");
    let expected = problem("doors.api.listen_port", "required", "ADM-2.9");
    assert_eq!(check(&installation), expected);
}

#[test]
fn adm_10_8_adm_10_15_a_place_is_its_path_or_its_file_address() {
    let mut installation = Installation::new("path-places");
    let root = text_of(installation.root());
    let copy =
        format!("\n[storage.seals_copy]\nurl = \"{root}/seals_copy\"\nmax_bytes = \"20GB\"\n");
    installation.configuration.push_str(&copy);
    installation.configure();
    assert_eq!(check(&installation), "ok\n");
    let address = format!("file:///{}", root.trim_start_matches('/'));
    for place in ["durable", "seals", "work", "seals_copy"] {
        let url = |root: &str| format!("url = \"{root}/{place}\"");
        installation.change(&url(&root), &url(&address));
    }
    assert_eq!(check(&installation), "ok\n");
}
