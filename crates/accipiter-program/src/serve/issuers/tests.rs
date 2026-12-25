//! The record of the changes of the issuers over a durable place in memory, whose reads wait
//! once so that two replicas read before either claims (AUD-3.6, test
//! cases 4b to 4e). The waits advance the test clock.

mod doubles;

use std::collections::BTreeSet;
use std::future::Future;
use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::Duration;

use accipiter_identity::ComparedIssuer;
use accipiter_ports::{IssuerChange, IssuerChangeKind, ScopeChanges, UtcTimestamp};
use serde_json::Value;

use super::*;
use doubles::{Audit, Memory, Time};
use file::IssuersFile;

fn issuer(id: &str, scopes: &[&str]) -> ComparedIssuer {
    ComparedIssuer {
        id: id.to_owned(),
        issuer: format!("https://{id}.example"),
        user_type: "internal".to_owned(),
        lane: "screen".to_owned(),
        jwks_uri: None,
        max_scopes: scopes.iter().map(|&scope| scope.to_owned()).collect(),
        machine_clients: BTreeSet::new(),
        agent_clients: BTreeSet::new(),
        allow_external_machines: false,
        tls_trust_bundle: None,
    }
}

fn corp(scopes: &[&str]) -> ComparedIssuers {
    ComparedIssuers::from_issuers(vec![issuer("corp", scopes), issuer("dev", &[])])
}

fn run<T>(future: impl Future<Output = T>) -> T {
    tokio::runtime::Builder::new_current_thread()
        .build()
        .unwrap()
        .block_on(future)
}

/// Runs the record of `issuers` over `store` and `audit` by `time`.
fn record(
    store: &Memory,
    audit: &Audit,
    issuers: &ComparedIssuers,
    time: &Time,
) -> Result<(), IssuersNotRecorded> {
    run(record_issuer_changes(
        store,
        audit,
        issuers,
        time.claim_time(),
    ))
}

#[test]
fn aud_3_6_a_first_start_records_every_issuer_as_added_and_keeps_the_position() {
    let (store, audit, time) = (Memory::default(), Audit::default(), Time::new());
    let issuers = corp(&["accipiter:query"]);
    record(&store, &audit, &issuers, &time).unwrap();
    let changes = audit.changes();
    assert_eq!(changes.len(), 1);
    let kinds: Vec<(&str, IssuerChangeKind)> = changes[0]
        .iter()
        .map(|change| (change.issuer_id.as_str(), change.change))
        .collect();
    assert_eq!(
        kinds,
        vec![
            ("corp", IssuerChangeKind::Added),
            ("dev", IssuerChangeKind::Added)
        ]
    );
    let file = store.file();
    assert_eq!(file["hash"], Value::from(issuers.hash()));
    assert_eq!(file["chain_id"], Value::from("chain"));
    assert_eq!(file["seq"], Value::from(2));
    assert_eq!(file.get("claimed_at"), None);
}

#[test]
fn aud_3_6_test_case_4b_a_scope_added_to_corp_is_recorded() {
    let (store, audit, time) = (Memory::default(), Audit::default(), Time::new());
    record(&store, &audit, &corp(&["accipiter:query"]), &time).unwrap();
    let wider = corp(&["accipiter:query", "accipiter:operate"]);
    record(&store, &audit, &wider, &time).unwrap();
    let changes = audit.changes();
    assert_eq!(changes.len(), 2);
    assert_eq!(
        changes[1],
        vec![IssuerChange {
            issuer_id: "corp".to_owned(),
            change: IssuerChangeKind::Changed,
            fields: vec!["max_scopes"],
            scopes: Some(ScopeChanges {
                added: vec!["accipiter:operate".to_owned()],
                removed: Vec::new(),
            }),
        }]
    );
    assert_eq!(store.file()["seq"], Value::from(3));
}

#[test]
fn aud_3_6_test_case_4c_two_replicas_starting_at_once_write_one_record() {
    let (store, audit) = (Arc::new(Memory::default()), Arc::new(Audit::default()));
    let time = Arc::new(Time::new());
    record(&store, &audit, &corp(&[]), &time).unwrap();
    let changed = Arc::new(corp(&["accipiter:operate"]));
    let outcomes = run(async {
        let replicas: Vec<_> = (0..2)
            .map(|_| {
                let (store, audit) = (Arc::clone(&store), Arc::clone(&audit));
                let (changed, time) = (Arc::clone(&changed), Arc::clone(&time));
                tokio::spawn(async move {
                    let time = time.claim_time();
                    record_issuer_changes(store.as_ref(), audit.as_ref(), &changed, time).await
                })
            })
            .collect();
        let mut outcomes = Vec::new();
        for replica in replicas {
            outcomes.push(replica.await.unwrap());
        }
        outcomes
    });
    assert_eq!(outcomes, vec![Ok(()), Ok(())]);
    assert_eq!(
        audit.changes().len(),
        2,
        "the first start, then exactly one change"
    );
}

#[test]
fn aud_3_6_test_case_4d_a_restart_with_no_change_writes_no_record() {
    let (store, audit, time) = (Memory::default(), Audit::default(), Time::new());
    let issuers = corp(&["accipiter:query"]);
    record(&store, &audit, &issuers, &time).unwrap();
    record(&store, &audit, &issuers, &time).unwrap();
    assert_eq!(audit.changes().len(), 1);
}

/// A claim of `issuers`, over the recorded `previous`, made `age` before the clock of `time`.
fn claim_left(
    store: &Memory,
    issuers: &ComparedIssuers,
    previous: &ComparedIssuers,
    time: &Time,
    age: Duration,
) {
    let now = time.clock.now_utc().unix_nanoseconds();
    let claimed_at =
        UtcTimestamp::from_unix_nanoseconds(now - i128::try_from(age.as_nanos()).unwrap());
    let bytes = IssuersFile::claim(&issuers.hash(), issuers, previous, claimed_at)
        .bytes()
        .unwrap();
    let key = ObjectKey::new(ISSUERS_FILE).unwrap();
    let objects = store
        .0
        .lock()
        .unwrap()
        .0
        .get(&key)
        .map(|(_, version)| version.clone());
    let _ = store.write(&key, bytes, objects.as_ref());
}

#[test]
fn aud_3_6_test_case_4e_a_claim_61_seconds_old_is_taken_over_and_completed() {
    let (store, audit, time) = (Memory::default(), Audit::default(), Time::new());
    let before = corp(&["accipiter:query"]);
    record(&store, &audit, &before, &time).unwrap();
    let wider = corp(&["accipiter:query", "accipiter:operate"]);
    claim_left(&store, &wider, &before, &time, Duration::from_secs(61));
    record(&store, &audit, &wider, &time).unwrap();
    let changes = audit.changes();
    assert_eq!(changes.len(), 2);
    assert_eq!(changes[1][0].fields, vec!["max_scopes"]);
    assert_eq!(*time.waited.lock().unwrap(), Duration::ZERO);
    let file = store.file();
    assert_eq!(file["hash"], Value::from(wider.hash()));
    assert_eq!(file["seq"], Value::from(3));
    assert_eq!(file.get("claimed_at"), None);
}

#[test]
fn aud_3_6_a_fresh_claim_is_waited_for_until_it_is_60_seconds_old() {
    let (store, audit, time) = (Memory::default(), Audit::default(), Time::new());
    let issuers = corp(&[]);
    claim_left(
        &store,
        &issuers,
        &ComparedIssuers::default(),
        &time,
        Duration::from_secs(20),
    );
    record(&store, &audit, &issuers, &time).unwrap();
    assert_eq!(*time.waited.lock().unwrap(), Duration::from_secs(40));
    assert_eq!(audit.changes().len(), 1, "taken over once 60 seconds old");
}

#[test]
fn aud_3_6_a_claim_of_other_issuers_is_replaced_at_once_from_the_issuers_last_recorded() {
    let (store, audit, time) = (Memory::default(), Audit::default(), Time::new());
    let before = corp(&["accipiter:query"]);
    record(&store, &audit, &before, &time).unwrap();
    claim_left(&store, &corp(&[]), &before, &time, Duration::ZERO);
    let wider = corp(&["accipiter:query", "accipiter:operate"]);
    record(&store, &audit, &wider, &time).unwrap();
    assert_eq!(*time.waited.lock().unwrap(), Duration::ZERO);
    let scopes = audit.changes()[1][0].scopes.clone().unwrap();
    assert_eq!(scopes.added, vec!["accipiter:operate".to_owned()]);
    assert_eq!(scopes.removed, Vec::<String>::new());
}

#[test]
fn aud_3_6_a_record_that_cannot_be_written_stops_the_start_and_a_later_start_records_it() {
    let (store, audit, time) = (Memory::default(), Audit::default(), Time::new());
    record(&store, &audit, &corp(&[]), &time).unwrap();
    audit.refuses.store(true, Ordering::SeqCst);
    let wider = corp(&["accipiter:operate"]);
    assert_eq!(
        record(&store, &audit, &wider, &time),
        Err(IssuersNotRecorded)
    );
    audit.refuses.store(false, Ordering::SeqCst);
    record(&store, &audit, &wider, &time).unwrap();
    assert_eq!(
        audit.changes().len(),
        2,
        "the next start records the change"
    );
    assert_eq!(*time.waited.lock().unwrap(), CLAIM_PATIENCE);
}

#[test]
fn aud_3_6_a_file_that_is_not_one_of_issuers_stops_the_start() {
    let (store, audit, time) = (Memory::default(), Audit::default(), Time::new());
    let key = ObjectKey::new(ISSUERS_FILE).unwrap();
    let _ = store.write(&key, b"not json".to_vec(), None);
    assert_eq!(
        record(&store, &audit, &corp(&[]), &time),
        Err(IssuersNotRecorded)
    );
    assert_eq!(audit.changes(), Vec::<Vec<IssuerChange>>::new());
}
