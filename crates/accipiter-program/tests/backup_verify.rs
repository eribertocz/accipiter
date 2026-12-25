//! `accipiter backup verify` over a copy of the places of a stopped replica (ADM-10.9): the real
//! binary, the copy a real replica left, and what each change to that copy makes it answer.

#[cfg(test)]
mod common;

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use common::installation::{Installation, RECEIPT_SEED};
use common::served::Served;

const UNAVAILABLE: &str = "ACC_AUD_UNAVAILABLE\n";

/// The files under `directory` with their content, the lock of a running replica excepted.
#[cfg(test)]
fn contents(directory: &Path) -> BTreeMap<PathBuf, Vec<u8>> {
    let mut found = BTreeMap::new();
    for entry in std::fs::read_dir(directory).expect("the directory is listed") {
        let path = entry.expect("the entry is read").path();
        if path.ends_with("_accipiter") {
            continue;
        }
        if path.is_dir() {
            found.extend(contents(&path));
        } else {
            let content = std::fs::read(&path).expect("the file is read");
            found.insert(path, content);
        }
    }
    found
}

/// Copies the durable and seals places of `installation` to its directory `copy`, removing an
/// earlier copy.
#[cfg(test)]
fn copy(installation: &Installation) {
    let root = installation.root();
    let target = root.join("copy");
    if target.exists() {
        std::fs::remove_dir_all(&target).expect("the earlier copy is removed");
    }
    for place in ["durable", "seals"] {
        for (path, content) in contents(&root.join(place)) {
            let name = path.strip_prefix(root).expect("it is under the root");
            let file = target.join(name);
            let directory = file.parent().expect("a file has a directory");
            std::fs::create_dir_all(directory).expect("the directory is created");
            std::fs::write(&file, content).expect("the file is written");
        }
    }
}

/// An installation whose replica ran once and stopped, with a copy of its places.
#[cfg(test)]
fn stopped(name: &str) -> Installation {
    let installation = Installation::new(name);
    let served = Served::start(&installation);
    let token = served.exchange(
        "POST /dev/token HTTP/1.1\r\nHost: a\r\nContent-Type: application/json\r\n\
         Content-Length: 19\r\nConnection: close\r\n\r\n{\"subject\":\"alice\"}",
    );
    assert!(token.starts_with("HTTP/1.1 200"), "{token}");
    assert_eq!(served.stop().status, Some(0));
    copy(&installation);
    installation
}

/// The output and the status of `backup verify` of the copy, with `more` options.
#[cfg(test)]
fn verified(installation: &Installation, more: &[&str]) -> (String, i32) {
    let command = [
        "backup",
        "verify",
        "--config",
        "accipiter.toml",
        "--source",
        "copy",
    ];
    let run = installation.run(&[&command[..], more].concat());
    assert_eq!(run.stderr, "");
    (run.stdout, run.status)
}

/// The files of the copy under `folder`, in order.
#[cfg(test)]
fn copied(installation: &Installation, folder: &str) -> Vec<PathBuf> {
    contents(&installation.root().join("copy").join(folder))
        .into_keys()
        .collect()
}

#[test]
fn adm_10_9_a_good_copy_is_intact_and_nothing_is_written() {
    let mut installation = stopped("backup-good");
    let before = contents(installation.root());
    assert_eq!(verified(&installation, &[]), ("intact\n".to_owned(), 0));
    assert_eq!(contents(installation.root()), before);
    let root = common::installation::text_of(installation.root());
    installation.change(
        &format!("url = \"{root}/durable\""),
        &format!("url = \"{root}/missing\""),
    );
    for secret in ["mergus", "receipt", "session", "master"] {
        std::fs::remove_file(installation.secret_file(secret)).expect("the secret is removed");
    }
    assert_eq!(
        verified(&installation, &[]),
        ("intact\n".to_owned(), 0),
        "it uses only the seal signing key of the configuration"
    );
}

#[test]
fn adm_10_9_a_changed_block_and_a_missing_sealed_block_are_broken() {
    let installation = stopped("backup-broken");
    let blocks = copied(&installation, "durable/audit");
    let block = std::fs::read_to_string(&blocks[0]).expect("the block is read");
    let changed = block.replacen("\"seq\":1", "\"seq\":1,\"x\":1", 1);
    assert_ne!(changed, block);
    std::fs::write(&blocks[0], changed).expect("the block is changed");
    let (text, status) = verified(&installation, &[]);
    assert!(
        text.starts_with("ACC_AUD_INTEGRITY_BROKEN: record_hash "),
        "{text}"
    );
    assert_eq!(status, 1);
    copy(&installation);
    std::fs::remove_file(blocks.last().expect("the copy has blocks")).expect("it is removed");
    let (text, status) = verified(&installation, &[]);
    assert!(
        text.contains("ACC_AUD_INTEGRITY_BROKEN: seal_mismatch seal "),
        "{text}"
    );
    assert_eq!(status, 1);
}

#[test]
fn adm_10_9_aud_9_3a_a_summary_that_is_not_valid_is_broken() {
    let installation = stopped("backup-summary");
    let chain_id = "0193a1b2-7c3d-7e4f-8a5b-6c7d8e9f0a01";
    let folder = installation
        .root()
        .join("copy/durable/audit-summaries")
        .join(chain_id);
    std::fs::create_dir_all(&folder).expect("the directory is created");
    let unsigned = format!(
        "{{\"chain_id\":\"{chain_id}\",\"first_seq\":1,\"last_hash\":\"sha256:0\",\
         \"last_seq\":4,\"period\":\"2026-11-25\"}}"
    );
    std::fs::write(folder.join("2026-11-25.json"), unsigned).expect("the summary is written");
    let (text, status) = verified(&installation, &[]);
    let line = format!("ACC_AUD_INTEGRITY_BROKEN: summary_signature {chain_id} 4\n");
    assert!(text.ends_with(&line), "{text}");
    assert_eq!(status, 1);
}

#[test]
fn adm_10_9_only_the_configured_key_and_those_of_keys_are_trusted() {
    let installation = stopped("backup-keys");
    let own = copied(&installation, "seals/seal-keys");
    let jwk = std::fs::read_to_string(&own[0]).expect("the public key is read");
    std::fs::write(
        installation.root().join("keys.json"),
        format!("{{\"keys\":[{jwk}]}}"),
    )
    .expect("the key set is written");
    std::fs::write(installation.root().join("invalid.json"), "[]").expect("it is written");
    installation.write_secret("seal", &RECEIPT_SEED.replace('1', "5"));
    let (text, status) = verified(&installation, &[]);
    assert!(
        text.starts_with("ACC_AUD_INTEGRITY_BROKEN: seal_signature seal "),
        "{text}"
    );
    assert_eq!(status, 1);
    let keys = verified(&installation, &["--keys", "keys.json"]);
    assert_eq!(keys, ("intact\n".to_owned(), 0));
    let (text, status) = verified(&installation, &["--keys", "invalid.json"]);
    assert!(text.starts_with("ACC_ADM_USAGE_INVALID: backup verify\n"));
    assert_eq!(status, 2);
}

#[test]
fn adm_10_9_an_object_of_another_form_or_a_missing_place_is_unavailable() {
    let installation = stopped("backup-forms");
    let own = copied(&installation, "seals/seal-keys");
    std::fs::write(&own[0], "{\"kty\":\"OKP\"}").expect("the public key is changed");
    assert_eq!(verified(&installation, &[]), (UNAVAILABLE.to_owned(), 1));
    for (name, content) in [
        (
            "receipts/018f0000-0000-7000-8000-000000000001",
            "one line\n",
        ),
        ("receipt-keys/other.json", "{}"),
        ("session-keys/other.json", "{}"),
        ("adoptions/production/x.json", "{}"),
        ("models/active", "[]"),
        ("identity/issuers.json", "{}"),
        ("audit-expiry/2026-11-25.json", "{}"),
    ] {
        copy(&installation);
        let file = installation.root().join("copy/durable").join(name);
        let directory = file.parent().expect("a file has a directory");
        std::fs::create_dir_all(directory).expect("the directory is created");
        std::fs::write(&file, content).expect("the object is written");
        let answer = verified(&installation, &[]);
        assert_eq!(answer, (UNAVAILABLE.to_owned(), 1), "{name}");
    }
    copy(&installation);
    std::fs::remove_dir_all(installation.root().join("copy/seals")).expect("it is removed");
    assert_eq!(verified(&installation, &[]), (UNAVAILABLE.to_owned(), 1));
}

#[test]
fn adm_10_9_the_check_runs_beside_the_replica_and_leaves_its_places_unchanged() {
    let installation = stopped("backup-beside");
    let served = Served::start(&installation);
    let places = || {
        let root = installation.root();
        (
            contents(&root.join("durable")),
            contents(&root.join("seals")),
        )
    };
    let before = places();
    assert_eq!(verified(&installation, &[]), ("intact\n".to_owned(), 0));
    assert_eq!(places(), before);
    assert_eq!(served.stop().status, Some(0));
}
