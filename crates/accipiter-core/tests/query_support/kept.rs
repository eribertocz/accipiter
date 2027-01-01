//! Kept requests for the detailed levels of a receipt and the comparison: a signed receipt
//! with its payload, its start and end records with the sealed request, the model version and
//! the publication it pinned.

use std::num::NonZeroU64;

use accipiter_contracts::{RequestId, SignedReceipt, Timestamp};
use accipiter_ports::{
    AdoptionEntry, AuditLink, Identity, KeptRequest, ListedPublication, ManifestId, ReceiptOwner,
    SealedContent, SecurityContext, UserType, UtcTimestamp,
};
use serde_json::{Map, Value, json};

use super::{
    Harness, PINNED_MANIFEST, PINNED_REFERENCE_TIME, PINNED_TIME_ZONE, READABLE_UNTIL, identity,
    pinned_tables, publication_of, request,
};
use crate::query_support::compiler::PRODUCER;

/// The chain of every kept start record.
pub const CHAIN: &str = "0193a1b2-7c3d-7e4f-8a5b-6c7d8e9f0a1b";

/// The pinned model of every kept request.
pub fn pinned_model() -> String {
    "a".repeat(64)
}

/// A request to keep, with the defaults of [`Kept::new`].
#[derive(Clone)]
pub struct Kept {
    pub request_id: RequestId,
    pub seq: u64,
    pub identity: Identity,
    pub body: String,
    pub fingerprint: String,
    pub plan_hash: String,
    pub producer: String,
    pub end: Option<Value>,
}

impl Kept {
    /// The request `request_id` of [`identity`], at `seq` of [`CHAIN`], asking for `orders`,
    /// with the plan of the test compiler and an end record.
    pub fn new(request_id: &str, seq: u64) -> Self {
        Self {
            request_id: RequestId::parse(request_id).unwrap(),
            seq,
            identity: identity(),
            body: r#"{"contract":"accipiter.request","contract_version":"1.0.0","query":{"metrics":["sales.n"]}}"#.to_owned(),
            fingerprint: "acc-fp1:one".to_owned(),
            plan_hash: "a".repeat(64),
            producer: PRODUCER.to_owned(),
            end: Some(json!({
                "status": "ok",
                "rows": 3,
                "receipt_id": request_id,
            })),
        }
    }

    pub fn link(&self) -> AuditLink {
        AuditLink {
            chain_id: CHAIN.to_owned(),
            seq: NonZeroU64::new(self.seq).unwrap(),
            hash: format!("sha256:{:064}", self.seq),
        }
    }

    fn receipt(&self) -> SignedReceipt {
        SignedReceipt::try_from(format!("receipt.{}", self.request_id)).unwrap()
    }

    fn payload(&self) -> Map<String, Value> {
        let link = self.link();
        object(json!({
            "contract": "accipiter.receipt",
            "receipt_id": self.request_id.to_string(),
            "model": pinned_model(),
            "manifest_id": PINNED_MANIFEST,
            "data_versions_hash": format!("sha256:{}", "d".repeat(64)),
            "result": {"rows": 3, "fingerprint": self.fingerprint, "page_fingerprint": null},
            "engine": {"dialect": "test", "version": "1"},
            "audit_link": {"chain_id": link.chain_id, "seq": self.seq, "hash": link.hash},
        }))
    }

    fn start(&self) -> Map<String, Value> {
        let identity = &self.identity;
        object(json!({
                   "kind": "request",
                   "phase": "start",
                   "request_id": self.request_id.to_string(),
                   "lane": identity.lane.as_str(),
                   "identity": {
                       "issuer_id": identity.issuer_id.as_str(),
                       "subject": identity.subject.as_str(),
                       "user_type": match identity.user_type {
        UserType::Internal => "internal",
        UserType::External => "external",
        UserType::Machine => "machine",
        },
                       "actor": identity.actor,
                       "token_id": identity.token_id,
                   },
                   "scopes": identity.scopes.iter().map(|scope| scope.name()).collect::<Vec<_>>(),
                   "roles": identity.roles,
                   "attribute_names": identity.attributes.keys().collect::<Vec<_>>(),
                   "pinned": {
                       "model": pinned_model(),
                       "manifest_id": PINNED_MANIFEST,
                       "reference_time": PINNED_REFERENCE_TIME,
                       "time_zone": PINNED_TIME_ZONE,
                   },
                   "plan": {
                       "plan_hash": self.plan_hash,
                       "cache_key": "b".repeat(64),
                       "producer": self.producer,
                       "dialect": "test",
                       "data_source": "warehouse",
                   },
                   "sealed": {"period": "2027-01-15", "nonce": "bm9uY2U=", "ciphertext": "c2VhbGVk"},
               }))
    }

    fn end(&self) -> Option<Map<String, Value>> {
        self.end.as_ref().map(|outcome| {
            object(json!({
                "kind": "request",
                "phase": "end",
                "request_id": self.request_id.to_string(),
                "outcome": outcome,
                "timings_ms": {"receive": 1, "compile": 2, "execute": 7},
            }))
        })
    }
}

fn object(value: Value) -> Map<String, Value> {
    let Value::Object(object) = value else {
        panic!("an object");
    };
    object
}

/// The publication [`PINNED_MANIFEST`] as the list of adoptions gives it.
pub fn listed_pinned() -> ListedPublication {
    let publication = publication_of(PINNED_MANIFEST, pinned_tables());
    let entry = AdoptionEntry::new(
        ManifestId::new(PINNED_MANIFEST).unwrap(),
        UtcTimestamp::from_unix_nanoseconds(0),
        Timestamp::try_from("2027-01-15T06:00:00Z".to_owned()).unwrap(),
    );
    ListedPublication::new(
        entry,
        publication,
        UtcTimestamp::from_unix_nanoseconds(READABLE_UNTIL),
        true,
    )
}

impl Harness {
    /// Keeps `kept`: its receipt, its records with its sealed part, its model version and its
    /// publication.
    pub fn keep(&self, kept: &Kept) {
        let receipt = kept.receipt();
        let owner = ReceiptOwner::of(&kept.identity);
        let entry = (kept.request_id, owner, receipt.clone());
        self.kept.kept.lock().unwrap().push(entry);
        let payload = (receipt.as_str().to_owned(), kept.payload());
        self.receipts.payloads.lock().unwrap().push(payload);
        let record = KeptRequest::new(kept.start(), kept.end(), &kept.link());
        let sealed =
            SealedContent::new(&request(&kept.body), SecurityContext::of(&kept.identity)).unwrap();
        let history = (kept.request_id.to_string(), record, sealed);
        self.regeneration
            .history
            .requests
            .lock()
            .unwrap()
            .push(history);
        let content = (pinned_model(), b"model".to_vec());
        self.regeneration
            .versions
            .0
            .lock()
            .unwrap()
            .insert(content.0, content.1);
        let mut adoptions = self.regeneration.adoptions.0.lock().unwrap();
        if adoptions.is_empty() {
            adoptions.push(listed_pinned());
        }
    }
}
