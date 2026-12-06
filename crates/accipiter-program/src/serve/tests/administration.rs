//! `accipiter admin` end to end, against a running `serve` in development mode: the token of the
//! test issuer in a file, each command of 0.3.0, its outputs and exit statuses, and the `admin`
//! records it leaves (ADM-1.1, ADM-1.2, ADM-1.4, AUD-3.5).

use std::net::SocketAddr;
use std::path::{Path, PathBuf};

use serde_json::Value;

use super::end_to_end::{Replica, audit_records, conformance_model, post, serving, token};
use crate::admin;
use crate::command_line::admin::ServerAddress;
use crate::command_line::{AdminCommand, ModelCommand};

/// A token of the test issuer for `subject` with the scope `accipiter:admin` (IDN-12.7).
fn admin_token(address: SocketAddr, subject: &str) -> String {
    let body = format!(r#"{{"subject":"{subject}","scopes":["accipiter:admin"]}}"#);
    let (status, _, document) = post(address, "/dev/token", None, &body);
    assert!(status.ends_with("200 OK"), "{status}");
    let document: Value = serde_json::from_slice(&document).unwrap();
    document["access_token"].as_str().unwrap().to_owned()
}

/// `accipiter admin --server http://<address> --token-file <token_file> models <models>`.
fn run(address: SocketAddr, token_file: &Path, models: ModelCommand) -> crate::Outcome {
    admin::run(&AdminCommand {
        server: ServerAddress::new(&format!("http://{address}")).unwrap(),
        token_file: token_file.to_path_buf(),
        models,
    })
}

fn document(outcome: &crate::Outcome) -> Value {
    assert_eq!(outcome.status, 0, "{}", outcome.text);
    assert!(outcome.text.ends_with('\n'));
    serde_json::from_str(&outcome.text).unwrap()
}

/// A token file under `directory`, with one final line break.
fn token_file(directory: &Path, name: &str, token: &str) -> PathBuf {
    let path = directory.join(name);
    std::fs::write(&path, format!("{token}\n")).unwrap();
    path
}

#[test]
fn adm_1_4_admin_models_against_a_running_serve() {
    let (Some((configuration, publications, worker)), Some(model)) =
        (serving("admin"), conformance_model())
    else {
        return;
    };
    let root = root_of(&configuration);
    let replica = Replica::start(configuration, publications, worker);
    let address = replica.address;
    let secret = admin_token(address, "admin-2");
    let tokens = token_file(&root, "admin.token", &secret);
    let listed = run(address, &tokens, ModelCommand::List);
    assert!(!listed.text.contains(&secret));
    let listed = document(&listed);
    let canonical = accipiter_contracts::canonical::canonical_json(&listed).unwrap();
    assert_eq!(
        format!("{canonical}\n"),
        run(address, &tokens, ModelCommand::List).text
    );
    let active = &listed["models"][0];
    assert_eq!(active["status"], "active");
    let version = active["version"].as_str().unwrap().to_owned();
    manage(address, &tokens, &model.join("model.yaml"), &version);
    let records = admin_records(&root.join("durable"));
    assert!(records.contains(&(
        "adminActivateModel".to_owned(),
        Some(version.clone()),
        "end".to_owned(),
        Some("ok".to_owned())
    )));
    replica.stop();
    let unreachable = run(address, &tokens, ModelCommand::List);
    assert_eq!(unreachable.text, "ACC_INTERNAL: cannot reach the server\n");
    assert_eq!(unreachable.status, 1);
}

#[test]
fn adm_1_1_admin_without_the_admin_scope_or_without_a_token_is_refused() {
    let Some((configuration, publications, worker)) = serving("admin-refused") else {
        return;
    };
    let root = root_of(&configuration);
    let replica = Replica::start(configuration, publications, worker);
    let address = replica.address;
    let query = token_file(&root, "query.token", &token(address, "alice"));
    let refused = run(address, &query, ModelCommand::List);
    assert_eq!(
        refused.text,
        "ACC_IDN_SCOPE_INSUFFICIENT: The access token does not have the required scope.\n"
    );
    assert_eq!(refused.status, 1);
    let empty = token_file(&root, "empty.token", "");
    let missing = run(address, &empty, ModelCommand::List);
    let code = missing.text.split(':').next().unwrap();
    assert!(
        ["ACC_IDN_TOKEN_MISSING", "ACC_IDN_TOKEN_INVALID"].contains(&code),
        "{}",
        missing.text
    );
    assert_eq!(missing.status, 1);
    let unreadable = run(address, &root.join("absent.token"), ModelCommand::List);
    assert_eq!(unreadable.text, "token file cannot be read\n");
    assert_eq!(unreadable.status, 1);
    replica.stop();
    let records = admin_records(&root.join("durable"));
    assert!(records.contains(&(
        "adminListModels".to_owned(),
        None,
        "end".to_owned(),
        Some("error".to_owned())
    )));
    assert!(records.iter().all(|(_, _, phase, _)| phase == "end"));
}

/// The registration of `model`, already registered as `version`, its proposal, an approval by
/// the proposer, refused, and its activation, by the administrator of `tokens`.
fn manage(address: SocketAddr, tokens: &Path, model: &Path, version: &str) {
    let version = version.to_owned();
    let registered = run(
        address,
        tokens,
        ModelCommand::Register {
            file: model.to_path_buf(),
            label: Some("release 4".to_owned()),
        },
    );
    assert_eq!(document(&registered)["version"], version);
    let proposed = document(&run(
        address,
        tokens,
        ModelCommand::Propose(version.clone()),
    ));
    assert_eq!(proposed["proposed_by"], "dev:admin-2");
    let approved = run(address, tokens, ModelCommand::Approve(version.clone()));
    assert_eq!(
        approved.text,
        "ACC_ADM_SECOND_APPROVER_REQUIRED: A second approver is required.\n"
    );
    assert_eq!(approved.status, 1);
    let activated = document(&run(
        address,
        tokens,
        ModelCommand::Activate(version.clone()),
    ));
    assert_eq!(activated["status"], "active");
}

/// The directory of the test, which holds the secrets directory of `configuration`.
fn root_of(configuration: &crate::configuration::Configuration) -> PathBuf {
    configuration
        .secrets_directory
        .as_ref()
        .unwrap()
        .parent()
        .unwrap()
        .to_path_buf()
}

/// The `admin` records under `durable`: action, target, phase and status.
fn admin_records(durable: &Path) -> Vec<(String, Option<String>, String, Option<String>)> {
    audit_records(durable, "\"kind\":\"admin\"")
        .iter()
        .map(|record| {
            let text = |value: &Value| value.as_str().map(str::to_owned);
            (
                text(&record["asked"]["action"]).unwrap(),
                text(&record["asked"]["target"]),
                text(&record["phase"]).unwrap(),
                text(&record["outcome"]["status"]),
            )
        })
        .collect()
}
