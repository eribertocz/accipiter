//! `accipiter check --connect` in process, over local places: every target up, an issuer down
//! (the case 8 of `behavior/admin/configuration.md`), and nothing written (ADM-2.4a).

use std::collections::BTreeMap;
use std::io::{Read as _, Write as _};
use std::net::TcpListener;
use std::path::{Path, PathBuf};

use accipiter_identity::{Environment, IdentitySettings, RawIdentitySection};

use super::super::*;
use super::configuration;
use super::end_to_end::serving;
use crate::connect::{Line, issuer_lines, report, target_lines};

/// An issuer whose discovery fails and whose declared `jwks_uri` gives one Ed25519 key, at a
/// loopback address of its own; it answers `requests` requests, then stops.
fn issuer_up(requests: usize) -> String {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = listener.local_addr().unwrap();
    std::thread::spawn(move || {
        let x = accipiter_contracts::base64::encode_url(&[7; 32]);
        let body = format!(
            r#"{{"keys":[{{"kty":"OKP","crv":"Ed25519","x":"{x}","kid":"k1","use":"sig"}}]}}"#
        );
        for stream in listener.incoming().take(requests) {
            let mut stream = stream.unwrap();
            let mut request = [0_u8; 4096];
            let _ = stream.read(&mut request).unwrap();
            let response = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\
                 Connection: close\r\n\r\n{body}",
                body.len()
            );
            stream.write_all(response.as_bytes()).unwrap();
        }
    });
    format!("http://{address}")
}

/// An issuer `id` at `address`, with its keys at `address/keys`.
fn issuer(id: &str, address: &str) -> String {
    format!(
        "[[issuers]]\nid = \"{id}\"\nissuer = \"{address}\"\nuser_type = \"internal\"\n\
         lane = \"screen\"\nadvertise = false\nmax_scopes = [\"accipiter:query\"]\n\
         algorithms = [\"EdDSA\"]\njwks_uri = \"{address}/keys\"\n"
    )
}

fn identity(issuers: &str) -> IdentitySettings {
    let text = format!("resource = \"https://a.test.example\"\ndev_issuer = true\n{issuers}");
    let raw = toml::from_str::<RawIdentitySection>(&text).unwrap();
    IdentitySettings::check(raw, Environment::Development).unwrap()
}

/// Every file under `root`, with its content.
fn snapshot(root: &Path) -> BTreeMap<PathBuf, Vec<u8>> {
    let mut files = BTreeMap::new();
    let mut pending = vec![root.to_path_buf()];
    while let Some(directory) = pending.pop() {
        for entry in std::fs::read_dir(&directory).unwrap().flatten() {
            let path = entry.path();
            if path.is_dir() {
                pending.push(path);
            } else {
                files.insert(path.clone(), std::fs::read(&path).unwrap());
            }
        }
    }
    files
}

/// The secrets directory of `configuration`, with the credentials of the Mergus catalog.
fn with_mergus_credentials(configuration: &Configuration) {
    let directory = configuration.secrets_directory.as_ref().unwrap();
    let file = directory.join("mergus_catalog_read");
    std::fs::write(&file, "invented-access-key\ninvented-secret-key\n").unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o600)).unwrap();
    }
}

fn texts(lines: &[Line]) -> String {
    report(lines).text
}

#[test]
fn adm_2_4a_an_issuer_up_and_an_issuer_down_are_both_checked_in_order() {
    let up = issuer_up(1);
    let issuers = format!(
        "{}{}",
        issuer("down", "http://127.0.0.1:9"),
        issuer("up", &up)
    );
    let lines = issuer_lines(&identity(&issuers));
    assert_eq!(
        texts(&lines),
        "FAIL issuer down ACC_IDN_KEYS_UNAVAILABLE\nok issuer up\n"
    );
    assert_eq!(report(&lines).status, 1);
}

#[test]
fn adm_2_4a_with_an_issuer_down_every_target_is_reported_and_nothing_is_written() {
    let text = format!(
        "{}\n[[identity.issuers]]\nid = \"company\"\nissuer = \"http://127.0.0.1:9\"\n\
         user_type = \"internal\"\nlane = \"screen\"\nadvertise = false\n\
         max_scopes = [\"accipiter:query\"]\nalgorithms = [\"EdDSA\"]\n",
        super::DEVELOPMENT
    );
    let mut configuration = configuration("connect-down", &text);
    configuration.startup.sources = std::collections::BTreeSet::from(["gold".to_owned()]);
    with_mergus_credentials(&configuration);
    let root = configuration
        .secrets_directory
        .as_ref()
        .unwrap()
        .parent()
        .unwrap()
        .to_path_buf();
    let before = snapshot(&root);
    let mut lines = issuer_lines(&configuration.identity);
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    lines.extend(runtime.block_on(target_lines(&configuration, None)));
    assert_eq!(
        texts(&lines),
        "FAIL issuer company ACC_IDN_KEYS_UNAVAILABLE\n\
         FAIL data_source gold ACC_EXD_SOURCE_UNAVAILABLE\n\
         ok audit_log\nok seals\nok work_storage\nok secrets\n\
         FAIL active_model ACC_REC_NO_ACTIVE_MODEL\n\
         FAIL publication ACC_REC_NO_DATA_PUBLICATION\n"
    );
    assert_eq!(report(&lines).status, 1);
    assert_eq!(snapshot(&root), before, "check --connect writes nothing");
}

#[test]
fn adm_2_4a_every_target_up_exits_0() {
    let Some((configuration, publications, _)) = serving("connect-up") else {
        return;
    };
    with_mergus_credentials(&configuration);
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    let lines = runtime.block_on(target_lines(
        &configuration,
        publications.offered().as_ref(),
    ));
    let outcome = report(&lines);
    assert_eq!(
        outcome.text,
        "ok data_source conformance:catalog\nok audit_log\nok seals\nok work_storage\n\
         ok secrets\nok active_model\nok publication\n"
    );
    assert_eq!(outcome.status, 0);
}

#[test]
fn adm_2_4a_unsafe_permissions_of_the_secrets_store_are_reported() {
    let mut configuration = configuration("connect-secrets", super::DEVELOPMENT);
    let directory = configuration.secrets_directory.clone().unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&directory, std::fs::Permissions::from_mode(0o755)).unwrap();
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        let lines = runtime.block_on(target_lines(&configuration, None));
        let secrets = lines.iter().find(|line| line.target == "secrets").unwrap();
        assert_eq!(secrets.failure, Some("ACC_OPS_SECRETS_PERMISSIONS"));
    }
    configuration.secrets_directory = Some(directory.join("absent"));
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    let lines = runtime.block_on(target_lines(&configuration, None));
    let secrets = lines.iter().find(|line| line.target == "secrets").unwrap();
    assert!(secrets.failure.is_some());
}

#[test]
fn aud_7_2_the_seal_signing_key_is_one_of_the_secrets_checked() {
    let configuration = configuration("connect-seal-key", super::DEVELOPMENT);
    with_mergus_credentials(&configuration);
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    let secrets = |configuration: &Configuration| {
        let lines = runtime.block_on(target_lines(configuration, None));
        lines
            .into_iter()
            .find(|line| line.target == "secrets")
            .unwrap()
            .failure
    };
    assert_eq!(secrets(&configuration), None);
    let directory = configuration.secrets_directory.clone().unwrap();
    std::fs::remove_file(directory.join("accipiter_audit_seal_key")).unwrap();
    assert_eq!(secrets(&configuration), Some("ACC_OPS_SECRET_INVALID"));
}
