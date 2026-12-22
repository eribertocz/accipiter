//! ADM-10.5 and ADM-10.6: a secret read from the file at its path, and keys in hexadecimal
//! digits.

#![cfg(test)]

mod secrets_support;

use accipiter_storage::secrets::{SecretReader, SecretReference};
use secrets_support::*;

/// The private key of [`SIGNING_KEY`] as 64 hexadecimal digits (RFC 8410, section 10.3).
const SIGNING_SEED: &str = "d4ee72dbf913584ad5b6d8f1f769f8ad3afe7c28cbf1d4fbe097a88f44755842";

#[test]
fn adm_10_5_a_secret_is_read_from_the_file_at_its_path() {
    let path = directory("file");
    write(&path, "password", PASSWORD);
    let file = path.join("password");
    let reference = SecretReference::file(file.to_str().unwrap()).unwrap();
    let secrets = SecretReader::without_directory();
    assert_eq!(secrets.password(&reference).unwrap().as_str(), PASSWORD);
    assert_invalid(
        &secrets.password(&name("password")).unwrap_err(),
        "password",
    );
    for text in ["", "password", "./password", "../password"] {
        assert!(SecretReference::file(text).is_none(), "{text:?}");
    }
}

#[cfg(unix)]
#[test]
fn adm_10_5_the_file_and_not_its_directory_is_checked() {
    let path = directory("file-mode-alone");
    write(&path, "password", PASSWORD);
    set_mode(&path, 0o755);
    let file = path.join("password");
    let reference = SecretReference::file(file.to_str().unwrap()).unwrap();
    let secrets = SecretReader::without_directory();
    assert!(secrets.password(&reference).is_ok());
    set_mode(&file, 0o640);
    assert_permissions(&secrets.password(&reference).unwrap_err(), &file);
}

#[cfg(windows)]
#[test]
fn adm_10_5_the_file_and_not_its_directory_is_checked() {
    let path = directory("file-list-alone");
    write(&path, "password", PASSWORD);
    grant_read(&path, EVERYONE);
    let file = path.join("password");
    let reference = SecretReference::file(file.to_str().unwrap()).unwrap();
    let secrets = SecretReader::without_directory();
    assert!(secrets.password(&reference).is_ok());
    grant_read(&file, EVERYONE);
    assert_permissions(&secrets.password(&reference).unwrap_err(), &file);
}

#[test]
fn adm_10_6_a_signing_key_is_its_seed_in_64_hexadecimal_digits() {
    for text in [SIGNING_SEED.to_owned(), SIGNING_SEED.to_uppercase()] {
        let secrets = open_with("signing-hexadecimal", "signing", &text);
        let key = secrets.signing_key(&name("signing")).unwrap();
        assert_eq!(key.public_key(), SIGNING_PUBLIC_KEY.as_slice());
        let pem = open_with("signing-same", "signing", SIGNING_KEY);
        let same = pem.signing_key(&name("signing")).unwrap();
        assert_eq!(key.pkcs8(), same.pkcs8());
    }
}

#[test]
fn adm_10_6_an_encryption_key_is_64_hexadecimal_digits() {
    let digits = "000102030405060708090a0b0c0d0e0f101112131415161718191a1b1c1d1e1f";
    let secrets = open_with("encryption-hexadecimal", "cache", digits);
    let expected: Vec<u8> = (0..32).collect();
    let key = secrets.encryption_key(&name("cache")).unwrap();
    assert_eq!(key.as_bytes().as_slice(), expected.as_slice());
}

#[test]
fn adm_10_6_other_lengths_and_digits_are_refused() {
    let short = SIGNING_SEED.trim_end_matches("42");
    let long = format!("{SIGNING_SEED}00");
    let other = SIGNING_SEED.replacen('d', "g", 1);
    for content in [short, long.as_str(), other.as_str()] {
        let secrets = open_with("hexadecimal-invalid", "key", content);
        assert_invalid(&secrets.signing_key(&name("key")).unwrap_err(), "key");
        assert_invalid(&secrets.encryption_key(&name("key")).unwrap_err(), "key");
    }
}
