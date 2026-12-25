//! The form of the stored objects of the audit log (ADM-10.9): every object this crate writes is
//! valid, and one with another name or another content is not.

#![cfg(test)]

mod common;

use std::num::NonZeroU32;
use std::sync::Arc;
use std::time::Duration;

use accipiter_audit::{
    AuditDestination, BatchRefused, ConfirmedRecord, Expiry, ForwardSettings, SealKey,
    durable_form, publish_seal_key, seals_form,
};
use accipiter_ports::{ObjectForm, ObjectKey, PortFuture};
use common::raw::RawChain;
use common::reading::{Alarms, expiry_seals};
use common::seals::{Places, pkcs8};
use common::{MemoryStore, Time, block_on, sealed_start, settle};
use serde_json::json;

/// A security system that accepts every batch.
struct Accepting;

impl AuditDestination for Accepting {
    fn send<'a>(
        &'a self,
        _batch: &'a [ConfirmedRecord],
    ) -> PortFuture<'a, Result<(), BatchRefused>> {
        Box::pin(std::future::ready(Ok(())))
    }
}

/// Places with one object of every kind: an expired chain, sealed records, their forwarding, a
/// seal and its public key.
fn places_in_use() -> Places {
    let places = Places::new();
    let mut chain = RawChain::new("0193a1b2-7c3d-7e4f-8a5b-6c7d8e9f0a01");
    for day in [25, 27] {
        chain.push(
            &format!("2026-11-{day}T10:00:00.000000Z"),
            json!({ "kind": "system", "asked": { "action": "startup" } }),
        );
    }
    chain.write_groups(&places.durable, &[1, 1]);
    block_on(async {
        let replica = places.replica(7).await;
        let event = sealed_start(1);
        let recording = replica.log.record(&event);
        let advancing = async {
            for _ in 0..20 {
                settle().await;
                places.advance(Duration::from_millis(100));
            }
        };
        let (recorded, ()) = tokio::join!(recording, advancing);
        recorded.unwrap();
        let settings = ForwardSettings::new(100.try_into().unwrap());
        let forwarder = replica.log.forwarder(Accepting, settings);
        let forwarding = tokio::spawn(async move { forwarder.run().await });
        for _ in 0..20 {
            settle().await;
            places.advance(Duration::from_millis(100));
        }
        forwarding.abort();
        let expiry = Expiry::new(
            places.durable_store(),
            expiry_seals(&places),
            Time(Arc::clone(&places.time)),
            Arc::clone(&replica.log) as _,
            replica.chain_id(),
            NonZeroU32::new(1).unwrap(),
            Arc::new(Alarms::default()),
        );
        expiry.check().await.unwrap();
        replica.sealer.shutdown().await.unwrap();
        let key = SealKey::from_pkcs8(&pkcs8(9)).unwrap();
        publish_seal_key(&places.seals_store(), &key).await.unwrap();
    });
    places
}

/// The first folder of every object of `store`, each once; every object must have the form that
/// `form` checks, and none with the content `{}` or with another name.
fn folders(store: &MemoryStore, form: fn(&ObjectKey, &[u8]) -> ObjectForm) -> Vec<String> {
    let mut folders = Vec::new();
    for (key, bytes) in store.objects.lock().unwrap().iter() {
        assert_eq!(form(key, bytes), ObjectForm::Valid, "{key}");
        assert_eq!(form(key, b"{}"), ObjectForm::Invalid, "{key}");
        let renamed = ObjectKey::new(&format!("{key}.part")).unwrap();
        assert_eq!(form(&renamed, bytes), ObjectForm::Invalid, "{renamed}");
        folders.push(key.as_str().split('/').next().unwrap().to_owned());
    }
    folders.sort();
    folders.dedup();
    folders
}

#[test]
fn adm_10_9_every_object_of_the_audit_log_has_its_form() {
    let places = places_in_use();
    assert_eq!(
        folders(&places.durable, durable_form),
        [
            "audit",
            "audit-expiry",
            "audit-forward",
            "audit-keys",
            "audit-summaries"
        ]
    );
    assert_eq!(folders(&places.seals, seals_form), ["seal-keys", "seals"]);
    let other = ObjectKey::new("another/object.json").unwrap();
    assert_eq!(durable_form(&other, b""), ObjectForm::Undefined);
    assert_eq!(seals_form(&other, b""), ObjectForm::Undefined);
    let stamp = ObjectKey::new("seals/00000000000000000001.tsa-a.tsr").unwrap();
    assert_eq!(seals_form(&stamp, b"any"), ObjectForm::Valid);
}
