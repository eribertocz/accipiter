//! `serve` over local places (OPS-2.8, OPS-2.9, OPS-2.13): one replica only, the lock of the
//! directories, and the start-up log line of the protection of the audit log.

use std::sync::Mutex;

use accipiter_contracts::codes::StartupCode;
use accipiter_storage::places::{AuditProtection, ExpectedReplicas, StorageCode};
use tracing::field::{Field, Visit};
use tracing::span::{Attributes, Id, Record};
use tracing::{Event, Metadata, Subscriber};

use super::*;

/// What `start_serving` answers for `configuration`. A door that starts is kept running, with
/// its places, until the end of the test process, as `serve` keeps them.
fn started(configuration: Configuration) -> Result<(), ServeFailure> {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    runtime.block_on(async {
        let worker = PathBuf::from("accipiter-worker");
        start_serving(configuration, Arc::new(Publications::new()), None, worker)
            .await
            .map(drop)
    })
}

/// Test case 10 through `serve`: a local place with more than one replica expected.
#[test]
fn ops_2_9_serve_with_local_places_and_two_replicas_does_not_start() {
    let mut configuration = configuration("local-two-replicas", UPSTREAM);
    configuration.startup.expected_replicas = ExpectedReplicas::NotOne;
    let failure = started(configuration).unwrap_err();
    assert_eq!(
        failure,
        ServeFailure::Storage(StorageCode::Startup(StartupCode::OpsLocalPlaceShared))
    );
    assert_eq!(
        failure.line(),
        "ACC_OPS_LOCAL_PLACE_SHARED: A local storage directory is already used by another replica.\n"
    );
}

/// Test case 11 through `serve`: a second replica on the same directories does not start, and
/// the first keeps answering.
#[test]
fn ops_2_9_a_second_serve_on_the_same_directories_does_not_start() {
    let first = configuration("local-shared", UPSTREAM);
    let mut second = configuration("local-shared-second", UPSTREAM);
    second.startup.storage = first.startup.storage.clone();
    let running = launch(first);
    let address = running.address.unwrap();
    let failure = started(second).unwrap_err();
    assert_eq!(
        failure,
        ServeFailure::Storage(StorageCode::Startup(StartupCode::OpsLocalPlaceShared))
    );
    let response = get(address, "/healthz", None);
    assert!(response.starts_with("HTTP/1.1 200"), "{response}");
    running.stop();
}

/// The messages of the events recorded while it is the default subscriber.
#[derive(Default)]
struct Messages(Mutex<Vec<String>>);

struct MessageOf<'a>(&'a mut String);

impl Visit for MessageOf<'_> {
    fn record_debug(&mut self, field: &Field, value: &dyn std::fmt::Debug) {
        if field.name() == "message" {
            *self.0 = format!("{value:?}");
        }
    }
}

impl Subscriber for Messages {
    fn enabled(&self, _metadata: &Metadata<'_>) -> bool {
        true
    }

    fn new_span(&self, _span: &Attributes<'_>) -> Id {
        Id::from_u64(1)
    }

    fn record(&self, _span: &Id, _values: &Record<'_>) {}

    fn record_follows_from(&self, _span: &Id, _follows: &Id) {}

    fn event(&self, event: &Event<'_>) {
        let mut message = String::new();
        event.record(&mut MessageOf(&mut message));
        self.0.lock().unwrap().push(message);
    }

    fn enter(&self, _span: &Id) {}

    fn exit(&self, _span: &Id) {}
}

/// Test case 18, its start-up log line: a local seals place without a copy is `local_only`,
/// and the line says what that protects.
#[test]
fn ops_2_13_the_start_up_log_states_the_protection_of_the_audit_log() {
    let messages = Arc::new(Messages::default());
    let dispatch = tracing::Dispatch::new(Arc::clone(&messages));
    tracing::dispatcher::with_default(&dispatch, || {
        data::opening::log_audit_protection(AuditProtection::of(&local_storage(
            &std::env::temp_dir().join(format!("accipiter-protection-{}", std::process::id())),
        )));
    });
    let logged = messages.0.lock().unwrap().clone();
    assert_eq!(
        logged,
        [
            "audit log protection local_only: the seals are kept only on this computer: a change or \
          deletion of the seals is detected only while the computer and its disk survive"
        ]
    );
}
