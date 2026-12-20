//! The identity of each request, with test implementations of the interfaces: the token is
//! validated again for every request (IDN-5.2), the security context is built from the identity
//! of each request and kept by none (IDN-7.8), and the actor reaches the compiler and the audit
//! log without changing anything else (IDN-8.2).

#![cfg(test)]

mod query_support;

use std::collections::BTreeSet;
use std::net::IpAddr;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use accipiter_core::{
    AccessToken, Components, EventSink, IdentityRecord, PresentedToken, ProofContext, RequestPath,
    SeededRandomness, TestClock, TokenValidator, ValidatedIdentity,
};
use accipiter_ports::{AuditEvent, Identity, IdentityRejection, UtcTimestamp};
use query_support::{Harness, ORIGIN, identity, query_body, request};

/// Accepts its token as long as it is not revoked, and counts its validations.
struct RevocableValidator {
    validations: AtomicUsize,
    revoked: std::sync::atomic::AtomicBool,
}

impl TokenValidator for RevocableValidator {
    fn validate(
        &self,
        _token: &AccessToken,
        _proof: Option<&ProofContext>,
        _now: UtcTimestamp,
    ) -> Result<ValidatedIdentity, IdentityRejection> {
        self.validations.fetch_add(1, Ordering::SeqCst);
        if self.revoked.load(Ordering::SeqCst) {
            return Err(IdentityRejection::SignatureInvalid);
        }
        Ok(ValidatedIdentity {
            identity: identity(),
            events: Vec::new(),
        })
    }
}

struct Ignored;

impl EventSink for Ignored {
    fn record(&self, _record: &IdentityRecord) {}
}

fn authenticate(path: &RequestPath, origin: IpAddr) -> Result<Identity, ()> {
    let request_id = path.start().unwrap();
    let presented = PresentedToken::Header {
        token: AccessToken::new("same-token".to_owned()),
        proof: None,
    };
    tokio::runtime::Builder::new_current_thread()
        .build()
        .unwrap()
        .block_on(path.authenticate(&request_id, origin, presented))
        .map_err(|_| ())
}

/// Runs a query of `identity` through `harness` and returns how it ended.
fn run_as(harness: &Harness, caller: &Identity) -> bool {
    let received = harness.receive();
    let outcome = harness.runtime.block_on(async {
        harness
            .path
            .query(&received, caller, &request(&query_body("")))
            .await
            .map(|_| ())
    });
    harness.settle();
    outcome.is_ok()
}

fn with_actor(actor: Option<&str>) -> Identity {
    Identity {
        actor: actor.map(str::to_owned),
        ..identity()
    }
}

#[test]
fn idn_5_2_the_token_is_validated_again_for_every_request() {
    let validator = Arc::new(RevocableValidator {
        validations: AtomicUsize::new(0),
        revoked: std::sync::atomic::AtomicBool::new(false),
    });
    let path = RequestPath::new(Components {
        clock: Arc::new(TestClock::new(UtcTimestamp::from_unix_nanoseconds(0))),
        randomness: Arc::new(SeededRandomness::new(2)),
        validator: validator.clone(),
        events: Arc::new(Ignored),
        development: None,
    });
    assert!(authenticate(&path, ORIGIN).is_ok());
    assert!(authenticate(&path, ORIGIN).is_ok());
    assert_eq!(validator.validations.load(Ordering::SeqCst), 2);
    validator.revoked.store(true, Ordering::SeqCst);
    assert!(
        authenticate(&path, ORIGIN).is_err(),
        "an identity validated before is not reused"
    );
    assert_eq!(validator.validations.load(Ordering::SeqCst), 3);
}

#[test]
fn idn_7_8_each_request_is_compiled_with_the_context_of_its_own_identity() {
    let harness = Harness::new();
    let north = identity();
    let other = Identity {
        roles: BTreeSet::from(["auditor".to_owned()]),
        attributes: std::collections::BTreeMap::new(),
        ..identity()
    };
    for caller in [&north, &other, &north] {
        assert!(run_as(&harness, caller));
    }
    let seen = harness.compiler.seen.lock().unwrap().clone();
    let contexts: Vec<_> = seen
        .iter()
        .map(|seen| (seen.roles.clone(), seen.attributes.clone()))
        .collect();
    assert_eq!(
        contexts,
        [
            (north.roles.clone(), north.attributes.clone()),
            (other.roles.clone(), other.attributes.clone()),
            (north.roles.clone(), north.attributes.clone()),
        ]
    );
}

#[test]
fn idn_8_2_the_actor_reaches_the_compiler_and_the_audit_log_and_changes_nothing_else() {
    let harness = Harness::new();
    for actor in [None, Some("portal"), Some("agent-1")] {
        assert!(run_as(&harness, &with_actor(actor)));
    }
    let seen = harness.compiler.seen.lock().unwrap().clone();
    let actors: Vec<Option<&str>> = seen.iter().map(|seen| seen.actor.as_deref()).collect();
    assert_eq!(actors, [None, Some("portal"), Some("agent-1")]);
    let recorded: Vec<Option<String>> = harness
        .audit
        .events()
        .iter()
        .filter_map(|event| match event {
            AuditEvent::RequestStart(start) => Some(start.context.identity.clone()?.actor),
            _ => None,
        })
        .collect();
    assert_eq!(
        recorded,
        [None, Some("portal".to_owned()), Some("agent-1".to_owned())]
    );
    assert!(
        seen.iter()
            .all(|one| (&one.subject, &one.roles, &one.attributes)
                == (&seen[0].subject, &seen[0].roles, &seen[0].attributes)),
        "the same authorization"
    );
    let limits = harness.executor.limits.lock().unwrap().clone();
    assert_eq!(limits.len(), 3);
    assert!(
        limits.iter().all(|limit| *limit == limits[0]),
        "the same limits of rows"
    );
}
