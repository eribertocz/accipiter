//! What a case observes of a replica: the answer to a request, the ticket of a session it
//! opens, and the alarms its adopter raises (OPS-5.7).

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Debug;
use std::sync::{Arc, Mutex, PoisonError};

use accipiter_contracts::SessionTicket;
use accipiter_contracts::common::Door;
use accipiter_contracts::documents::audit_record::Purpose;
use accipiter_contracts::documents::session::OpenSessionBody;
use accipiter_contracts::stage_one::{RequestSizeLimit, check_request};
use accipiter_core::interfaces::{CacheUsage, PurgeRange, SessionOperation, SessionReply};
use accipiter_core::{AdminReceived, CachePurge, QueryPath, ResultItem};
use accipiter_ports::{Identity, IssuerId, Lane, Scope, Subject, UserType, UtcTimestamp};
use arrow::array::{Array, StringArray};
use arrow::compute::cast;
use arrow::datatypes::DataType;
use serde_json::Value;
use tracing::field::{Field, Visit};
use tracing::span::{Attributes, Id, Record};
use tracing::{Event, Metadata, Subscriber};

/// The question of every case: the total amount of the orders by status. The status of every
/// row of a publication's data names that publication, so each row of the answer tells which
/// publication it came from.
const QUESTION: &str = r#"{"contract": "accipiter.request", "contract_version": "1.0.0",
    "query": {"dimensions": ["orders.status"],
              "metrics": [{"metric": "total_amount", "alias": "total_amount"}]}SESSION}"#;

/// The answer to one request.
#[derive(Debug)]
pub(super) struct Answer {
    /// The publication each row names, one entry per row.
    pub(super) rows: Vec<String>,
    /// The `manifest_id` the receipt names.
    pub(super) manifest_id: String,
}

impl Answer {
    /// Asserts that every row came from `manifest_id` and that the receipt names it.
    pub(super) fn assert_only(&self, manifest_id: &str, what: &str) {
        assert!(!self.rows.is_empty(), "{what}: the answer has rows");
        assert!(
            self.rows.iter().all(|row| row == manifest_id),
            "{what}: every row comes from {manifest_id}: {self:?}"
        );
        assert_eq!(self.manifest_id, manifest_id, "{what}: the receipt");
    }

    /// The one publication every row and the receipt name; fails on a mix (SES-6.5).
    pub(super) fn publication(&self) -> &str {
        let named: BTreeSet<&String> = self.rows.iter().collect();
        assert_eq!(named.len(), 1, "one publication per answer: {self:?}");
        assert_eq!(
            named.first().map(|row| row.as_str()),
            Some(self.manifest_id.as_str()),
            "the receipt names the publication of the rows: {self:?}"
        );
        &self.manifest_id
    }
}

/// The analyst of the cases, whose identity is handed to the core directly.
pub(super) fn analyst() -> Identity {
    Identity {
        issuer_id: IssuerId::new("company".to_owned()).unwrap(),
        subject: Subject::new("analyst-1".to_owned()).unwrap(),
        user_type: UserType::Internal,
        lane: Lane::new("screen".to_owned()),
        scopes: BTreeSet::from([Scope::Query]),
        roles: BTreeSet::from(["analyst".to_owned()]),
        attributes: BTreeMap::new(),
        actor: None,
        token_id: None,
        expires_at: UtcTimestamp::from_unix_nanoseconds(i128::from(i64::MAX)),
    }
}

/// Opens a session on `path` and returns its ticket (SES-3).
pub(super) async fn open_session(path: &QueryPath) -> SessionTicket {
    let request_id = path.receive(Door::Api, Purpose::Query).unwrap().request_id;
    let received = path.received_session(request_id, Door::Api, "openSession");
    let operation = SessionOperation::Open(OpenSessionBody::default());
    let reply = path
        .session(&received, &analyst(), &operation, None)
        .await
        .unwrap();
    let SessionReply::Session(session) = reply else {
        panic!("opening answers a session");
    };
    session.ticket.unwrap()
}

/// Asks the question of the cases on `path`, with `ticket` when there is one.
pub(super) async fn ask(path: &QueryPath, ticket: Option<&SessionTicket>) -> Answer {
    let body = question(ticket);
    let request = check_request(body.as_bytes(), RequestSizeLimit::DEFAULT).unwrap();
    let received = path.receive(Door::Api, Purpose::Query).unwrap();
    let mut stream = path.query(&received, &analyst(), &request).await.unwrap();
    let mut items = Vec::new();
    while let Some(item) = stream.next().await {
        items.push(item);
    }
    let Some(ResultItem::Receipt(receipt)) = items.last() else {
        panic!("the result ends with its receipt: {items:?}");
    };
    let payload = receipt.as_str().split('.').nth(1).unwrap();
    let payload = accipiter_contracts::base64::decode_url(payload).unwrap();
    let payload: Value = serde_json::from_slice(&payload).unwrap();
    Answer {
        rows: statuses(&items),
        manifest_id: payload["manifest_id"].as_str().unwrap().to_owned(),
    }
}

/// A request of the administrator to `action`.
fn administration(path: &QueryPath, action: &'static str) -> AdminReceived {
    AdminReceived {
        request_id: path.receive(Door::Api, Purpose::Query).unwrap().request_id,
        action,
        target: None,
    }
}

/// The usage of the cache of `path` (CCH-10.1).
pub(super) async fn cache_usage(path: &QueryPath) -> Option<CacheUsage> {
    let received = administration(path, "adminCache");
    let state = path.cache_usage(&received, &analyst()).await.unwrap();
    state.map(|state| state.usage)
}

/// Purges `range` of the cache of `path` (CCH-10.2).
pub(super) async fn purge(path: &QueryPath, range: PurgeRange) -> CachePurge {
    let received = administration(path, "adminPurgeCache");
    let purged = path.purge_cache(&received, &analyst(), range).await;
    purged.unwrap()
}

/// The question of the cases, under `ticket` if there is one.
pub(super) fn question(ticket: Option<&SessionTicket>) -> String {
    let session = ticket.map_or_else(String::new, |ticket| {
        format!(r#", "session": "{}""#, ticket.as_str())
    });
    QUESTION.replace("SESSION", &session)
}

/// The code that refuses the question of the cases on `path`, or that ends its result.
pub(super) async fn refused(path: &QueryPath, ticket: Option<&SessionTicket>) -> String {
    let body = question(ticket);
    let request = check_request(body.as_bytes(), RequestSizeLimit::DEFAULT).unwrap();
    let received = path.receive(Door::Api, Purpose::Query).unwrap();
    let document = match path.query(&received, &analyst(), &request).await {
        Ok(mut stream) => loop {
            match stream.next().await {
                Some(ResultItem::Error(document)) => break document,
                Some(ResultItem::Batch(_)) => {}
                Some(ResultItem::Receipt(_) | ResultItem::Moved(_) | ResultItem::Bytes(_))
                | None => {
                    panic!("the question is refused")
                }
            }
        },
        Err(document) => *document,
    };
    serde_json::to_value(&document).unwrap()["code"]
        .as_str()
        .unwrap()
        .to_owned()
}

/// The status of every row of the result: the one text column of its batches.
pub(super) fn statuses(items: &[ResultItem]) -> Vec<String> {
    let mut rows = Vec::new();
    for item in items {
        let ResultItem::Batch(batch) = item else {
            continue;
        };
        let column = batch
            .columns()
            .iter()
            .find(|column| {
                matches!(
                    column.data_type(),
                    DataType::Utf8 | DataType::LargeUtf8 | DataType::Utf8View
                )
            })
            .unwrap();
        let column = cast(column, &DataType::Utf8).unwrap();
        let values = column.as_any().downcast_ref::<StringArray>().unwrap();
        rows.extend((0..values.len()).map(|row| values.value(row).to_owned()));
    }
    rows
}

/// The technical events a replica emits while the test watches, each as its fields with its
/// `target`.
#[derive(Clone, Default)]
pub(super) struct Events(Arc<Mutex<Vec<BTreeMap<String, String>>>>);

impl Events {
    /// Runs `watched` with these events as the default subscriber of the calling thread.
    pub(super) fn watch<T>(&self, watched: impl FnOnce() -> T) -> T {
        tracing::subscriber::with_default(self.clone(), watched)
    }

    /// The type of every alarm raised so far, from the metric `accipiter_alarms_total`, after
    /// checking that each one also has its technical event (OPS-5.7, SES-6.4).
    pub(super) fn alarms(&self) -> Vec<String> {
        let events = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        let metrics: Vec<String> = events
            .iter()
            .filter(|event| {
                event.get("metric").map(String::as_str) == Some("accipiter_alarms_total")
            })
            .map(|event| event["type"].clone())
            .collect();
        let stated: Vec<String> = events
            .iter()
            .filter_map(|event| event.get("alarm").cloned())
            .collect();
        assert_eq!(metrics, stated, "each alarm has its metric and its event");
        metrics
    }
}

/// The fields of one event.
struct Fields(BTreeMap<String, String>);

impl Visit for Fields {
    fn record_str(&mut self, field: &Field, value: &str) {
        self.0.insert(field.name().to_owned(), value.to_owned());
    }

    fn record_debug(&mut self, field: &Field, value: &dyn Debug) {
        self.0.insert(field.name().to_owned(), format!("{value:?}"));
    }
}

impl Subscriber for Events {
    fn enabled(&self, _metadata: &Metadata<'_>) -> bool {
        true
    }

    fn new_span(&self, _span: &Attributes<'_>) -> Id {
        Id::from_u64(1)
    }

    fn record(&self, _span: &Id, _values: &Record<'_>) {}

    fn record_follows_from(&self, _span: &Id, _follows: &Id) {}

    fn event(&self, event: &Event<'_>) {
        let mut fields = Fields(BTreeMap::new());
        fields
            .0
            .insert("target".to_owned(), event.metadata().target().to_owned());
        event.record(&mut fields);
        self.0
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push(fields.0);
    }

    fn enter(&self, _span: &Id) {}

    fn exit(&self, _span: &Id) {}
}
