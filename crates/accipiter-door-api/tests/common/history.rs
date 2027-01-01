//! Test implementations of what the detailed levels of a receipt and the comparison read, and a
//! way to keep a request for them: its receipt and payload, its start and end records with its
//! sealed part, the model version and the publication it pinned.

use std::num::NonZeroU64;
use std::sync::{Arc, Mutex};

use accipiter_contracts::{RequestId, SignedReceipt};
use accipiter_core::interfaces::{
    AdoptedPublications, AdoptionEntry, AdoptionLookupError, AuditLink, AuditReadError,
    KeptRequest, ListedPublication, ManifestId, ModelRegistryError, ModelVersion, ModelVersions,
    PlanDetail, PlanParameter, PortFuture, ReceiptOwner, RequestHistory, SealedContent,
    SecurityContext,
};
use accipiter_core::{Identity, Regeneration, UtcTimestamp};
use serde_json::{Map, Value, json};

use super::data::Data;
use super::sessions::publication;

/// The model of every kept request.
const MODEL: &str = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";

/// The kept requests, each with its decrypted sealed part.
#[derive(Default)]
pub struct TestHistory(pub Mutex<Vec<(String, KeptRequest, SealedContent)>>);

impl RequestHistory for TestHistory {
    fn kept_request<'a>(
        &'a self,
        request_id: &'a str,
        link: &'a AuditLink,
    ) -> PortFuture<'a, Result<Option<KeptRequest>, AuditReadError>> {
        let record = format!("{}:{}", link.chain_id, link.seq);
        let found = self
            .0
            .lock()
            .unwrap()
            .iter()
            .find(|(id, kept, _)| id == request_id && kept.record() == record)
            .map(|(_, kept, _)| kept.clone());
        Box::pin(async move { Ok(found) })
    }

    fn unseal<'a>(
        &'a self,
        request: &'a KeptRequest,
    ) -> PortFuture<'a, Result<SealedContent, AuditReadError>> {
        let found = self
            .0
            .lock()
            .unwrap()
            .iter()
            .find(|(_, kept, _)| kept.record() == request.record())
            .map(|(_, _, sealed)| sealed.clone())
            .ok_or(AuditReadError::Internal);
        Box::pin(async move { found })
    }
}

/// The one registered model version, [`MODEL`].
pub struct TestVersions;

impl ModelVersions for TestVersions {
    fn model_content<'a>(
        &'a self,
        version: &'a ModelVersion,
    ) -> PortFuture<'a, Result<Vec<u8>, ModelRegistryError>> {
        let found = (version.as_str() == MODEL)
            .then(|| b"m".to_vec())
            .ok_or(ModelRegistryError::NotFound);
        Box::pin(async move { found })
    }
}

/// The one adopted publication, that of the test sessions.
pub struct TestAdoptions;

impl AdoptedPublications for TestAdoptions {
    fn by_manifest_id<'a>(
        &'a self,
        manifest_id: &'a ManifestId,
    ) -> PortFuture<'a, Result<Option<ListedPublication>, AdoptionLookupError>> {
        let publication = publication();
        let found = (publication.manifest_id() == manifest_id).then(|| {
            let entry = AdoptionEntry::new(
                manifest_id.clone(),
                UtcTimestamp::from_unix_nanoseconds(0),
                "2026-11-28T06:00:00Z".to_owned().try_into().unwrap(),
            );
            ListedPublication::new(
                entry,
                publication,
                UtcTimestamp::from_unix_nanoseconds(i128::from(i64::MAX)),
                true,
            )
        });
        Box::pin(async move { Ok(found) })
    }

    fn by_instant(
        &self,
        _at: UtcTimestamp,
    ) -> PortFuture<'_, Result<Option<ListedPublication>, AdoptionLookupError>> {
        Box::pin(async { Ok(None) })
    }
}

fn object(value: Value) -> Map<String, Value> {
    let Value::Object(object) = value else {
        panic!("an object");
    };
    object
}

impl Data {
    /// Keeps the request `request_id`, at `seq` of the test chain, made by `identity` with the
    /// request document `body`.
    pub fn keep_request(&self, request_id: &str, seq: u64, identity: &Identity, body: &str) {
        let id = RequestId::parse(request_id).unwrap();
        let link = AuditLink {
            chain_id: "0193a1b2-7c3d-7e4f-8a5b-6c7d8e9f0a1b".to_owned(),
            seq: NonZeroU64::new(seq).unwrap(),
            hash: format!("sha256:{seq:064}"),
        };
        let receipt = SignedReceipt::try_from(format!("kept.{request_id}")).unwrap();
        let entry = (ReceiptOwner::of(identity), receipt.clone());
        self.kept.kept.lock().unwrap().insert(id, entry);
        let payload = object(json!({
            "receipt_id": request_id,
            "manifest_id": publication().manifest_id().as_str(),
            "data_versions_hash": format!("sha256:{}", "d".repeat(64)),
            "engine": {"dialect": "test", "version": "1"},
            "result": {"rows": 3, "fingerprint": "fp-3-6"},
            "audit_link": {"chain_id": link.chain_id, "seq": seq, "hash": link.hash},
        }));
        let payloads = &self.receipts.payloads;
        payloads
            .lock()
            .unwrap()
            .push((receipt.as_str().to_owned(), payload));
        let start = start_record(request_id, identity);
        let kept = KeptRequest::new(start, None, &link);
        let request = accipiter_contracts::read_str(body).unwrap();
        let sealed = SealedContent::new(&request, SecurityContext::of(identity)).unwrap();
        let history = (request_id.to_owned(), kept, sealed);
        self.history.0.lock().unwrap().push(history);
    }
}

/// The start record of `request_id`, made by `identity`, with the plan of the test compiler.
fn start_record(request_id: &str, identity: &Identity) -> Map<String, Value> {
    object(json!({
        "kind": "request",
        "phase": "start",
        "request_id": request_id,
        "lane": "screen",
        "identity": {
            "issuer_id": identity.issuer_id.as_str(),
            "subject": identity.subject.as_str(),
            "user_type": "internal",
            "actor": identity.actor,
            "token_id": null,
        },
        "scopes": identity.scopes.iter().map(|scope| scope.name()).collect::<Vec<_>>(),
        "roles": identity.roles,
        "attribute_names": identity.attributes.keys().collect::<Vec<_>>(),
        "pinned": {
            "model": MODEL,
            "manifest_id": publication().manifest_id().as_str(),
            "reference_time": "2026-11-28T08:00:00Z",
            "time_zone": "UTC",
        },
        "plan": {
            "plan_hash": "a".repeat(64),
            "cache_key": "b".repeat(64),
            "producer": "compiler 1.0.0",
            "dialect": "test",
            "data_source": "warehouse",
        },
    }))
}

/// The regeneration component over `history`, the one model version and the one publication.
pub fn regeneration(history: &Arc<TestHistory>) -> Regeneration {
    Regeneration {
        history: history.clone(),
        model_versions: Arc::new(TestVersions),
        adoptions: Arc::new(TestAdoptions),
    }
}

/// The detail of the one plan of the test compiler: its one parameter is masked.
pub fn plan_detail() -> PlanDetail {
    PlanDetail {
        sql: "SELECT count(*) AS n FROM sales.orders WHERE email = $1".to_owned(),
        parameters: vec![PlanParameter {
            position: 1,
            logical_type: json!({"kind": "string"}),
            value: None,
        }],
        lineage: json!([{"output": "n"}]),
        explanation: json!([]),
        warnings: json!([]),
    }
}
