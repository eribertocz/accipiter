//! OPS-4.1, OPS-4.1a and OPS-4.2: the secrets directory, its permission check and secret files.

#![cfg(test)]

mod secrets_support;

use std::fs;

use accipiter_contracts::codes::StartupCode;
use accipiter_storage::secrets::{SecretReader, SecretReference};
use secrets_support::*;

#[test]
fn ops_4_1_private_directory_with_private_files_opens() {
    let path = directory("private");
    write(&path, "password", PASSWORD);
    let secrets = SecretReader::open(&path).unwrap();
    assert_eq!(
        secrets.password(&name("password")).unwrap().as_str(),
        PASSWORD
    );
}

#[test]
fn ops_4_1_name_is_one_file_name() {
    for text in ["", ".", "..", "a/b", "../password", "a\\b", "/password"] {
        assert!(SecretReference::named(text).is_none(), "{text:?}");
    }
    assert_eq!(name("receipt-signing").as_str(), "receipt-signing");
}

#[cfg(unix)]
#[test]
fn ops_4_1_directory_with_a_group_or_other_bit_does_not_open() {
    for mode in [0o710, 0o750, 0o701, 0o705, 0o740, 0o704, 0o720, 0o702] {
        let path = directory("directory-mode");
        set_mode(&path, mode);
        let error = SecretReader::open(&path).unwrap_err();
        assert_permissions(&error, &path);
        set_mode(&path, 0o700);
    }
}

#[cfg(unix)]
#[test]
fn ops_4_1_file_with_a_group_or_other_bit_does_not_open() {
    for mode in [0o640, 0o604, 0o620, 0o602, 0o610, 0o601, 0o644] {
        let path = directory("file-mode");
        write(&path, "password", PASSWORD);
        set_mode(&path.join("password"), mode);
        let error = SecretReader::open(&path).unwrap_err();
        assert_permissions(&error, &path.join("password"));
    }
}

#[cfg(unix)]
#[test]
fn ops_4_1_symbolic_link_is_checked_on_its_target() {
    let outside = directory("link-target");
    write(&outside, "target", PASSWORD);
    let path = directory("link");
    std::os::unix::fs::symlink(outside.join("target"), path.join("password")).unwrap();
    let secrets = SecretReader::open(&path).unwrap();
    assert_eq!(
        secrets.password(&name("password")).unwrap().as_str(),
        PASSWORD
    );
    set_mode(&outside.join("target"), 0o644);
    let error = SecretReader::open(&path).unwrap_err();
    assert_permissions(&error, &path.join("password"));
}

#[cfg(unix)]
#[test]
fn ops_4_1_subdirectory_is_checked_on_its_own_mode_only() {
    let path = directory("subdirectory");
    let inner = path.join("inner");
    fs::create_dir(&inner).unwrap();
    set_mode(&inner, 0o700);
    fs::write(inner.join("loose"), PASSWORD).unwrap();
    set_mode(&inner.join("loose"), 0o644);
    assert!(SecretReader::open(&path).is_ok());
    set_mode(&inner, 0o750);
    let error = SecretReader::open(&path).unwrap_err();
    assert_permissions(&error, &inner);
}

#[test]
fn ops_4_1_missing_directory_does_not_open() {
    let path = directory("missing").join("absent");
    let error = SecretReader::open(&path).unwrap_err();
    assert_permissions(&error, &path);
}

#[cfg(windows)]
#[test]
fn ops_4_1_directory_readable_by_everyone_or_users_does_not_open() {
    for identifier in [EVERYONE, USERS] {
        let path = directory("directory-list");
        write(&path, "password", PASSWORD);
        grant_read(&path, identifier);
        let error = SecretReader::open(&path).unwrap_err();
        assert_permissions(&error, &path);
    }
}

#[cfg(windows)]
#[test]
fn ops_4_1_file_readable_by_everyone_or_users_does_not_open() {
    for identifier in [EVERYONE, USERS] {
        let path = directory("file-list");
        write(&path, "password", PASSWORD);
        grant_read(&path.join("password"), identifier);
        let error = SecretReader::open(&path).unwrap_err();
        assert_permissions(&error, &path.join("password"));
    }
}

#[cfg(windows)]
#[test]
fn ops_4_1_owner_system_and_administrators_only_opens() {
    let path = directory("restricted-list");
    write(&path, "password", PASSWORD);
    write(&path, "cache", ENCRYPTION_KEY);
    let secrets = SecretReader::open(&path).unwrap();
    assert_eq!(
        secrets.password(&name("password")).unwrap().as_str(),
        PASSWORD
    );
    assert!(secrets.encryption_key(&name("cache")).is_ok());
}

#[cfg(windows)]
#[test]
fn ops_4_1_file_made_readable_after_open_is_refused_when_read() {
    let path = directory("list-after-open");
    write(&path, "password", PASSWORD);
    let secrets = SecretReader::open(&path).unwrap();
    grant_read(&path.join("password"), EVERYONE);
    let error = secrets.password(&name("password")).unwrap_err();
    assert_permissions(&error, &path.join("password"));
}

#[cfg(windows)]
#[test]
fn ops_4_1_symbolic_link_is_checked_on_its_target_list() {
    let outside = directory("list-link-target");
    write(&outside, "target", PASSWORD);
    let path = directory("list-link");
    std::os::windows::fs::symlink_file(outside.join("target"), path.join("password")).unwrap();
    let secrets = SecretReader::open(&path).unwrap();
    assert_eq!(
        secrets.password(&name("password")).unwrap().as_str(),
        PASSWORD
    );
    grant_read(&outside.join("target"), USERS);
    let error = SecretReader::open(&path).unwrap_err();
    assert_permissions(&error, &path.join("password"));
}

#[test]
fn ops_4_1a_a_signing_key_is_read_from_pkcs8_pem() {
    let secrets = open_with("signing", "signing", SIGNING_KEY);
    let key = secrets.signing_key(&name("signing")).unwrap();
    assert_eq!(key.public_key(), SIGNING_PUBLIC_KEY.as_slice());
    assert_eq!(key.pkcs8().len(), 48);
    assert_eq!(&key.pkcs8()[..2], [0x30, 0x2e].as_slice());
}

#[test]
fn ops_4_1a_an_invalid_signing_key_is_refused() {
    let broken = SIGNING_KEY.replace("MC4C", "MC5C");
    let other_label = SIGNING_KEY.replace("PRIVATE KEY", "EC PRIVATE KEY");
    for content in [
        broken.as_str(),
        other_label.as_str(),
        ENCRYPTION_KEY,
        "",
        "-----BEGIN PRIVATE KEY-----\n-----END PRIVATE KEY-----",
    ] {
        let secrets = open_with("signing-invalid", "signing", content);
        let error = secrets.signing_key(&name("signing")).unwrap_err();
        assert_invalid(&error, "signing");
    }
}

#[test]
fn ops_4_1a_an_encryption_key_is_32_bytes_of_base64url() {
    let secrets = open_with("encryption", "cache", ENCRYPTION_KEY);
    let key = secrets.encryption_key(&name("cache")).unwrap();
    let expected: Vec<u8> = (0..32).collect();
    assert_eq!(key.as_bytes().as_slice(), expected.as_slice());
}

#[test]
fn ops_4_1a_an_invalid_encryption_key_is_refused() {
    let padded = format!("{ENCRYPTION_KEY}=");
    let short = ENCRYPTION_KEY.get(..42).unwrap();
    let standard_alphabet = "yMnKy8zNzs/Q0dLT1NXW19jZ2tvc3d7f4OHi4+Tl5uc";
    let non_canonical = "AAECAwQFBgcICQoLDA0ODxAREhMUFRYXGBkaGxwdHh9";
    for content in [
        padded.as_str(),
        short,
        standard_alphabet,
        non_canonical,
        "",
        SIGNING_KEY,
    ] {
        let secrets = open_with("encryption-invalid", "cache", content);
        let error = secrets.encryption_key(&name("cache")).unwrap_err();
        assert_invalid(&error, "cache");
    }
}

#[test]
fn ops_4_1a_s3_credentials_are_two_lines() {
    for separator in ["\n", "\r\n"] {
        let content = format!("{ACCESS_KEY_ID}{separator}{SECRET_ACCESS_KEY}\n");
        let secrets = open_with("s3", "place", &content);
        let credentials = secrets.s3_credentials(&name("place")).unwrap();
        assert_eq!(credentials.access_key_id(), ACCESS_KEY_ID);
        assert_eq!(credentials.secret_access_key(), SECRET_ACCESS_KEY);
    }
}

#[test]
fn ops_4_1a_invalid_s3_credentials_are_refused() {
    let one_line = ACCESS_KEY_ID.to_owned();
    let three_lines = format!("{ACCESS_KEY_ID}\n{SECRET_ACCESS_KEY}\nmore");
    let empty_second = format!("{ACCESS_KEY_ID}\n");
    let empty_first = format!("\n{SECRET_ACCESS_KEY}");
    let two_breaks = format!("{ACCESS_KEY_ID}\n{SECRET_ACCESS_KEY}\n\n");
    for content in [
        &one_line,
        &three_lines,
        &empty_second,
        &empty_first,
        &two_breaks,
    ] {
        let secrets = open_with("s3-invalid", "place", content);
        let error = secrets.s3_credentials(&name("place")).unwrap_err();
        assert_invalid(&error, "place");
    }
}

#[test]
fn ops_4_1a_a_password_is_one_line() {
    let secrets = open_with("password", "password", PASSWORD);
    assert_eq!(
        secrets.password(&name("password")).unwrap().as_str(),
        PASSWORD
    );
}

#[test]
fn ops_4_1a_an_invalid_password_is_refused() {
    let two_lines = format!("{PASSWORD}\nsecond");
    for content in [two_lines.as_str(), "", "\n", "carriage\rreturn"] {
        let secrets = open_with("password-invalid", "password", content);
        let error = secrets.password(&name("password")).unwrap_err();
        assert_invalid(&error, "password");
    }
}

#[test]
fn ops_4_1a_exactly_one_final_line_break_is_removed() {
    for (content, expected) in [
        (format!("{PASSWORD}\n"), Some(PASSWORD)),
        (format!("{PASSWORD}\r\n"), Some(PASSWORD)),
        (format!("{PASSWORD}\n\n"), None),
        (format!("{PASSWORD}\r\n\r\n"), None),
        (format!("{PASSWORD}\n\r\n"), None),
        (format!("{PASSWORD} "), Some("invented password 7 ")),
    ] {
        let secrets = open_with("line-break", "password", &content);
        let result = secrets.password(&name("password"));
        match expected {
            Some(value) => assert_eq!(result.unwrap().as_str(), value),
            None => assert_invalid(&result.unwrap_err(), "password"),
        }
    }
    let key = format!("{ENCRYPTION_KEY}\r\n");
    let secrets = open_with("line-break-key", "cache", &key);
    assert!(secrets.encryption_key(&name("cache")).is_ok());
    let pem = format!("{SIGNING_KEY}\n");
    let secrets = open_with("line-break-pem", "signing", &pem);
    assert!(secrets.signing_key(&name("signing")).is_ok());
}

#[test]
fn ops_4_1a_a_file_that_is_not_utf_8_is_refused() {
    let path = directory("not-utf-8");
    let file = path.join("password");
    fs::write(&file, [0x66, 0xff, 0x66]).unwrap();
    restrict(&file, false);
    let secrets = SecretReader::open(&path).unwrap();
    let error = secrets.password(&name("password")).unwrap_err();
    assert_invalid(&error, "password");
}

#[test]
fn ops_4_1a_a_missing_file_is_refused() {
    let secrets = SecretReader::open(directory("missing-file")).unwrap();
    let error = secrets.password(&name("absent")).unwrap_err();
    assert_invalid(&error, "absent");
}

#[test]
fn ops_4_1a_a_wrong_use_is_refused() {
    let secrets = open_with("wrong-use", "signing", SIGNING_KEY);
    assert_invalid(
        &secrets.encryption_key(&name("signing")).unwrap_err(),
        "signing",
    );
    assert_invalid(
        &secrets.s3_credentials(&name("signing")).unwrap_err(),
        "signing",
    );
    assert_invalid(&secrets.password(&name("signing")).unwrap_err(), "signing");
    let secrets = open_with("wrong-use-key", "cache", ENCRYPTION_KEY);
    assert_invalid(&secrets.signing_key(&name("cache")).unwrap_err(), "cache");
}

fn assert_hidden(text: &str) {
    for content in [
        "MC4CAQAwBQYDK2VwBCIEINTuctv5E1hK1bbY8fdp",
        "AAECAwQFBgcICQoLDA0ODxAREhMUFRYXGBkaGxwdHh8",
        ACCESS_KEY_ID,
        SECRET_ACCESS_KEY,
        PASSWORD,
        "[0, 1, 2",
        "212, 238",
    ] {
        assert!(!text.contains(content), "{text}");
    }
}

#[test]
fn ops_4_2_debug_of_each_value_shows_no_content() {
    let path = directory("debug");
    write(&path, "signing", SIGNING_KEY);
    write(&path, "cache", ENCRYPTION_KEY);
    write(
        &path,
        "place",
        &format!("{ACCESS_KEY_ID}\n{SECRET_ACCESS_KEY}"),
    );
    write(&path, "password", PASSWORD);
    let secrets = SecretReader::open(&path).unwrap();
    assert_hidden(&format!(
        "{:?}",
        secrets.signing_key(&name("signing")).unwrap()
    ));
    assert_hidden(&format!(
        "{:?}",
        secrets.encryption_key(&name("cache")).unwrap()
    ));
    assert_hidden(&format!(
        "{:?}",
        secrets.s3_credentials(&name("place")).unwrap()
    ));
    assert_hidden(&format!(
        "{:?}",
        secrets.password(&name("password")).unwrap()
    ));
    assert_hidden(&format!("{secrets:?}"));
}

#[test]
fn ops_4_2_errors_show_no_content() {
    let path = directory("error-content");
    write(
        &path,
        "password",
        &format!("{PASSWORD}\n{SECRET_ACCESS_KEY}"),
    );
    write(&path, "cache", &format!("{SECRET_ACCESS_KEY}\n"));
    let secrets = SecretReader::open(&path).unwrap();
    for error in [
        secrets.password(&name("password")).unwrap_err(),
        secrets.encryption_key(&name("cache")).unwrap_err(),
        secrets.s3_credentials(&name("cache")).unwrap_err(),
    ] {
        assert_hidden(&format!("{error:?}"));
        assert_hidden(&error.to_string());
    }
}

#[test]
fn ops_4_2_messages_are_the_fixed_messages() {
    assert_eq!(
        StartupCode::OpsSecretInvalid.message(),
        "A secret does not have the form its use requires."
    );
    assert_eq!(
        StartupCode::OpsSecretsPermissions.message(),
        "The secrets store has unsafe permissions."
    );
    let secrets = SecretReader::open(directory("message")).unwrap();
    let error = secrets.password(&name("absent")).unwrap_err();
    assert!(error.to_string().starts_with(error.code().message()));
}

#[test]
fn ops_4_1a_a_tls_private_key_is_one_pem_private_key_in_any_of_its_three_forms() {
    for label in ["PRIVATE KEY", "RSA PRIVATE KEY", "EC PRIVATE KEY"] {
        let pem = SIGNING_KEY.replace("PRIVATE KEY", label);
        for content in [pem.clone(), format!("{pem}\n"), format!("{pem}\r\n")] {
            let secrets = open_with("tls-key", "tls", &content);
            let key = secrets.tls_private_key(&name("tls")).unwrap();
            assert_eq!(key.pem(), pem, "{label}");
            assert!(!format!("{key:?}").contains("MC4C"));
        }
    }
}

#[test]
fn ops_4_1a_a_tls_private_key_that_is_not_one_pem_private_key_is_refused() {
    let two = format!("{SIGNING_KEY}\n{SIGNING_KEY}");
    let certificate = SIGNING_KEY.replace("PRIVATE KEY", "CERTIFICATE");
    let mixed = SIGNING_KEY.replace("END PRIVATE KEY", "END EC PRIVATE KEY");
    let broken = SIGNING_KEY.replace("MC4C", "MC4");
    let trailing = format!("{SIGNING_KEY}\n\n");
    for content in [
        two.as_str(),
        certificate.as_str(),
        mixed.as_str(),
        broken.as_str(),
        trailing.as_str(),
        ENCRYPTION_KEY,
        "",
        "-----BEGIN PRIVATE KEY-----\n-----END PRIVATE KEY-----",
    ] {
        let secrets = open_with("tls-key-invalid", "tls", content);
        let error = secrets.tls_private_key(&name("tls")).unwrap_err();
        assert_invalid(&error, "tls");
        assert!(!error.to_string().contains("MC4C"));
    }
}

#[test]
fn ops_4_1a_a_missing_tls_private_key_is_refused() {
    let secrets = SecretReader::open(directory("tls-key-missing")).unwrap();
    let error = secrets.tls_private_key(&name("tls")).unwrap_err();
    assert_invalid(&error, "tls");
}

#[cfg(unix)]
#[test]
fn ops_4_1_a_tls_private_key_made_readable_after_open_is_refused_when_read() {
    let path = directory("tls-key-open");
    write(&path, "tls", SIGNING_KEY);
    let secrets = SecretReader::open(&path).unwrap();
    set_mode(&path.join("tls"), 0o640);
    let error = secrets.tls_private_key(&name("tls")).unwrap_err();
    assert_permissions(&error, &path.join("tls"));
}
