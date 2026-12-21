//! The record of the changes of the issuers over a durable place in memory, whose reads wait
//! once so that two replicas read before either claims (AUD-3.6, test cases 4b to 4d).

use std::collections::{BTreeMap, BTreeSet};
use std::future::{Future, ready};
use std::num::NonZeroU64;
use std::pin::Pin;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::task::{Context, Poll};

use accipiter_identity::ComparedIssuer;
use accipiter_ports::{
    AuditError, IssuerChange, IssuerChangeKind, ObjectEntry, PortFuture, RecordPosition,
    ScopeChanges, StoredObject, UtcTimestamp,
};

use super::*;

/// The objects of the place, each with its version, and the count of writes.
type Objects = (BTreeMap<ObjectKey, (Vec<u8>, Version)>, u64);

/// The durable place in memory; a version is the number of the write that made it.
#[derive(Default)]
struct Memory(Mutex<Objects>);

impl Memory {
    fn write(
        &self,
        key: &ObjectKey,
        bytes: Vec<u8>,
        expected: Option<&Version>,
    ) -> ConditionalWrite {
        let mut objects = self.0.lock().unwrap();
        let current = objects.0.get(key).map(|(_, version)| version.clone());
        if current.as_ref() != expected {
            return ConditionalWrite::Rejected;
        }
        objects.1 += 1;
        let version = Version::new(Some(objects.1.to_string()), None);
        objects.0.insert(key.clone(), (bytes, version.clone()));
        ConditionalWrite::Written(version)
    }

    fn file(&self) -> Value {
        let objects = self.0.lock().unwrap();
        let (bytes, _) = &objects.0[&ObjectKey::new(ISSUERS_FILE).unwrap()];
        serde_json::from_slice(bytes).unwrap()
    }
}

/// A value given after the task yields once.
struct AfterYield<T>(Option<T>, bool);

impl<T: Unpin> Future for AfterYield<T> {
    type Output = T;

    fn poll(mut self: Pin<&mut Self>, context: &mut Context<'_>) -> Poll<T> {
        if self.1 {
            return Poll::Ready(self.0.take().unwrap());
        }
        self.1 = true;
        context.waker().wake_by_ref();
        Poll::Pending
    }
}

impl ObjectStore for Memory {
    fn create(
        &self,
        key: &ObjectKey,
        bytes: Vec<u8>,
    ) -> impl Future<Output = Result<ConditionalWrite, StoreError>> + Send {
        ready(Ok(self.write(key, bytes, None)))
    }

    fn update(
        &self,
        key: &ObjectKey,
        bytes: Vec<u8>,
        expected: &Version,
    ) -> impl Future<Output = Result<ConditionalWrite, StoreError>> + Send {
        ready(Ok(self.write(key, bytes, Some(expected))))
    }

    fn read(
        &self,
        key: &ObjectKey,
    ) -> impl Future<Output = Result<Option<StoredObject>, StoreError>> + Send {
        let objects = self.0.lock().unwrap();
        let found = objects.0.get(key).map(|(bytes, version)| StoredObject {
            bytes: bytes.clone(),
            version: version.clone(),
        });
        AfterYield(Some(Ok(found)), false)
    }

    fn list(
        &self,
        _prefix: Option<&ObjectKey>,
    ) -> impl Future<Output = Result<Vec<ObjectEntry>, StoreError>> + Send {
        ready(Ok(Vec::new()))
    }
}

/// An audit log that keeps the events it is given, or refuses them.
#[derive(Default)]
struct Audit {
    events: Mutex<Vec<AuditEvent>>,
    refuses: AtomicBool,
    seq: AtomicU64,
}

impl Audit {
    fn changes(&self) -> Vec<Vec<IssuerChange>> {
        let events = self.events.lock().unwrap();
        events
            .iter()
            .map(|event| match event {
                AuditEvent::IssuersChanged { changes } => changes.clone(),
                other => panic!("not a change of the issuers: {other:?}"),
            })
            .collect()
    }
}

impl AuditTrail for Audit {
    fn record<'a>(
        &'a self,
        event: &'a AuditEvent,
    ) -> PortFuture<'a, Result<RecordPosition, AuditError>> {
        if self.refuses.load(Ordering::SeqCst) {
            return Box::pin(ready(Err(AuditError::Unavailable)));
        }
        self.events.lock().unwrap().push(event.clone());
        let seq = self.seq.fetch_add(1, Ordering::SeqCst) + 2;
        Box::pin(ready(Ok(RecordPosition {
            chain_id: "chain".to_owned(),
            seq: NonZeroU64::new(seq).unwrap(),
            hash: format!("sha256:{}", "0".repeat(64)),
            recorded_at: UtcTimestamp::from_unix_nanoseconds(0),
        })))
    }
}

fn issuer(id: &str, scopes: &[&str]) -> ComparedIssuer {
    ComparedIssuer {
        id: id.to_owned(),
        issuer: format!("https://{id}.example"),
        user_type: "internal".to_owned(),
        lane: "screen".to_owned(),
        jwks_uri: None,
        max_scopes: scopes.iter().map(|&scope| scope.to_owned()).collect(),
        machine_clients: BTreeSet::new(),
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

#[test]
fn aud_3_6_a_first_start_records_every_issuer_as_added_and_keeps_the_position() {
    let (store, audit) = (Memory::default(), Audit::default());
    let issuers = corp(&["accipiter:query"]);
    run(record_issuer_changes(&store, &audit, &issuers)).unwrap();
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
}

#[test]
fn aud_3_6_test_case_4b_a_scope_added_to_corp_is_recorded() {
    let (store, audit) = (Memory::default(), Audit::default());
    run(record_issuer_changes(
        &store,
        &audit,
        &corp(&["accipiter:query"]),
    ))
    .unwrap();
    let wider = corp(&["accipiter:query", "accipiter:operate"]);
    run(record_issuer_changes(&store, &audit, &wider)).unwrap();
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
    run(record_issuer_changes(
        store.as_ref(),
        audit.as_ref(),
        &corp(&[]),
    ))
    .unwrap();
    let changed = Arc::new(corp(&["accipiter:operate"]));
    let outcomes = run(async {
        let replicas: Vec<_> = (0..2)
            .map(|_| {
                let (store, audit, changed) =
                    (Arc::clone(&store), Arc::clone(&audit), Arc::clone(&changed));
                tokio::spawn(async move {
                    record_issuer_changes(store.as_ref(), audit.as_ref(), &changed).await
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
    let (store, audit) = (Memory::default(), Audit::default());
    let issuers = corp(&["accipiter:query"]);
    run(record_issuer_changes(&store, &audit, &issuers)).unwrap();
    run(record_issuer_changes(&store, &audit, &issuers)).unwrap();
    assert_eq!(audit.changes().len(), 1);
}

#[test]
fn aud_3_6_a_record_that_cannot_be_written_stops_the_start_and_keeps_the_change_for_later() {
    let (store, audit) = (Memory::default(), Audit::default());
    run(record_issuer_changes(&store, &audit, &corp(&[]))).unwrap();
    let before = store.file();
    audit.refuses.store(true, Ordering::SeqCst);
    let wider = corp(&["accipiter:operate"]);
    let refused = run(record_issuer_changes(&store, &audit, &wider));
    assert_eq!(refused, Err(IssuersNotRecorded));
    assert_eq!(store.file(), before, "the file is put back as it was");
    audit.refuses.store(false, Ordering::SeqCst);
    run(record_issuer_changes(&store, &audit, &wider)).unwrap();
    assert_eq!(
        audit.changes().len(),
        2,
        "the next start records the change"
    );
}

#[test]
fn aud_3_6_a_first_start_that_cannot_record_records_every_issuer_at_the_next_start() {
    let (store, audit) = (Memory::default(), Audit::default());
    audit.refuses.store(true, Ordering::SeqCst);
    let issuers = corp(&[]);
    assert_eq!(
        run(record_issuer_changes(&store, &audit, &issuers)),
        Err(IssuersNotRecorded)
    );
    audit.refuses.store(false, Ordering::SeqCst);
    run(record_issuer_changes(&store, &audit, &issuers)).unwrap();
    let changes = audit.changes();
    assert_eq!(changes.len(), 1);
    assert!(
        changes[0]
            .iter()
            .all(|change| change.change == IssuerChangeKind::Added)
    );
}

#[test]
fn aud_3_6_a_file_that_is_not_one_of_issuers_stops_the_start() {
    let (store, audit) = (Memory::default(), Audit::default());
    let key = ObjectKey::new(ISSUERS_FILE).unwrap();
    let _ = store.write(&key, b"not json".to_vec(), None);
    assert_eq!(
        run(record_issuer_changes(&store, &audit, &corp(&[]))),
        Err(IssuersNotRecorded)
    );
    assert_eq!(audit.changes(), Vec::<Vec<IssuerChange>>::new());
}
