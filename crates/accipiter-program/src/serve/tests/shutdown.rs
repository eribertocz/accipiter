//! An orderly shutdown of `serve` closes the chain of its audit log with the `system` record
//! `shutdown`, then stores the last seal in the seals place (AUD-6.4, AUD-7.1, AUD-7.3).

use serde_json::{Value, json};

use super::*;

/// The files under `directory`, recursively, in order of their paths.
fn files(directory: &Path) -> Vec<PathBuf> {
    let mut found = Vec::new();
    let mut entries: Vec<PathBuf> = std::fs::read_dir(directory).map_or_else(
        |_| Vec::new(),
        |entries| entries.map(|entry| entry.unwrap().path()).collect(),
    );
    entries.sort();
    for path in entries {
        if path.is_dir() {
            found.extend(files(&path));
        } else {
            found.push(path);
        }
    }
    found
}

fn json_of(path: &Path) -> Value {
    serde_json::from_slice(&std::fs::read(path).unwrap()).unwrap()
}

#[test]
fn aud_6_4_an_orderly_shutdown_writes_the_final_record_then_the_last_seal() {
    let configuration = configuration("shutdown", UPSTREAM);
    let root = configuration.secrets_directory.clone().unwrap();
    let root = root.parent().unwrap().to_path_buf();
    let running = launch(configuration);
    assert!(get(running.address.unwrap(), "/healthz", None).starts_with("HTTP/1.1 200"));
    running.stop();
    let groups = files(&root.join("durable").join("audit"));
    let records: Vec<Value> = groups
        .iter()
        .flat_map(|path| json_of(path).as_array().unwrap().clone())
        .collect();
    let last = records.last().unwrap();
    assert_eq!(last["kind"], "system");
    assert_eq!(last["asked"]["action"], "shutdown");
    let seals = files(&root.join("seals").join("seals"));
    assert_eq!(
        seals.last().unwrap().file_name().unwrap(),
        "00000000000000000001.json"
    );
    let seal = json_of(seals.last().unwrap());
    assert_eq!(
        seal["chains"],
        json!([{ "chain_id": last["chain_id"], "seq": last["seq"], "hash": last["hash"] }])
    );
    assert_eq!(seal["prev_seal_hash"], Value::Null);
}
