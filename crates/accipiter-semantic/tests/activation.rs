//! Proposing, approving and activating a model (ADM-3.4), and the atomic activation seen by
//! every replica (ADM-3.5), over a test implementation of the storage interface with the
//! conformance models of Menura (TST-3.5). Without them the tests skip with one line, or fail
//! when `CI` is set.

#![cfg(test)]

mod common;

use std::future::{Future, poll_fn};
use std::pin::pin;
use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::task::Poll;
use std::time::Duration;

use accipiter_ports::{
    ActiveModelState, ModelRegistry, ModelRegistryError, ModelVersion, ModelVersions, ObjectForm,
    ObjectKey, PublicationState, TestClock, UtcTimestamp,
};
use accipiter_semantic::{DurableModelRegistry, REREAD_INTERVAL, SecondApprover, model_form};
use common::{NOW, Shared, administrator, block_on, model, publication};

const FIRST: &str = "cat-state-valid-001";
const SECOND: &str = "cat-state-period-001";
const THIRD: &str = "cat-state-repeated-period-001";

struct Replica {
    registry: DurableModelRegistry<Shared>,
}

fn clock() -> Arc<TestClock> {
    Arc::new(TestClock::new(UtcTimestamp::from_unix_nanoseconds(NOW)))
}

fn replica(store: &Shared, clock: &Arc<TestClock>, second: SecondApprover) -> Replica {
    Replica {
        registry: DurableModelRegistry::new(store.clone(), clock.clone(), second),
    }
}

impl Replica {
    fn register(&self, name: &str, publication: &PublicationState) -> ModelVersion {
        let alice = administrator("company", "alice");
        block_on(
            self.registry
                .register(model(name).unwrap(), None, publication, &alice),
        )
        .unwrap()
        .entry()
        .version
        .clone()
    }
}

fn unknown() -> ModelVersion {
    ModelVersion::new(&"0".repeat(64)).unwrap()
}

#[test]
fn adm_3_4_an_unknown_version_is_not_found() {
    let Some(publication) = publication(FIRST) else {
        return;
    };
    let replica = replica(&Shared::default(), &clock(), SecondApprover::Required);
    let alice = administrator("company", "alice");
    let registry = &replica.registry;
    let failures = [
        block_on(registry.entry(&unknown(), &alice)).unwrap_err(),
        block_on(registry.propose(&unknown(), &alice)).unwrap_err(),
        block_on(registry.approve(&unknown(), &alice)).unwrap_err(),
        block_on(registry.activate(&unknown(), &PublicationState::None, &alice)).unwrap_err(),
        block_on(registry.activate(&unknown(), &publication, &alice)).unwrap_err(),
    ];
    for failure in failures {
        assert_eq!(failure, ModelRegistryError::NotFound);
        assert_eq!(failure.code().text(), "ACC_ADM_MODEL_NOT_FOUND");
    }
}

#[test]
fn adm_3_4_without_an_adopted_publication_activation_is_refused() {
    let (Some(valid), Some(other)) = (
        publication(FIRST),
        publication("cat-state-other-schema-001"),
    ) else {
        return;
    };
    let replica = replica(&Shared::default(), &clock(), SecondApprover::Required);
    let version = replica.register("cat-state-other-schema-001", &valid);
    let alice = administrator("company", "alice");
    let error = block_on(
        replica
            .registry
            .activate(&version, &PublicationState::None, &alice),
    )
    .unwrap_err();
    assert_eq!(error, ModelRegistryError::NoDataPublication);
    assert_eq!(error.code().text(), "ACC_REC_NO_DATA_PUBLICATION");
    let error = block_on(replica.registry.activate(&version, &other, &alice)).unwrap_err();
    let codes: Vec<&str> = error
        .diagnostics()
        .iter()
        .map(|diagnostic| diagnostic.code.as_str())
        .collect();
    assert_eq!(codes, ["WCAT-04"]);
    assert!(matches!(error, ModelRegistryError::Incompatible(_)));
    assert_eq!(error.code().text(), "ACC_ADM_MODEL_INCOMPATIBLE");
    assert_eq!(
        block_on(replica.registry.active()).unwrap(),
        ActiveModelState::None
    );
}

#[test]
fn adm_3_4_an_approval_requires_a_proposal() {
    let Some(publication) = publication(FIRST) else {
        return;
    };
    let replica = replica(&Shared::default(), &clock(), SecondApprover::Required);
    let version = replica.register(FIRST, &publication);
    let error = block_on(
        replica
            .registry
            .approve(&version, &administrator("company", "bob")),
    )
    .unwrap_err();
    assert_eq!(error, ModelRegistryError::NotProposed);
    assert_eq!(error.code().text(), "ACC_ADM_MODEL_NOT_PROPOSED");
}

#[test]
fn adm_3_4_the_approver_must_not_be_the_proposer() {
    let Some(publication) = publication(FIRST) else {
        return;
    };
    let replica = replica(&Shared::default(), &clock(), SecondApprover::Required);
    let version = replica.register(FIRST, &publication);
    let alice = administrator("company", "alice");
    let registry = &replica.registry;
    block_on(registry.propose(&version, &alice)).unwrap();
    let error = block_on(registry.approve(&version, &alice)).unwrap_err();
    assert_eq!(error, ModelRegistryError::SecondApproverRequired);
    assert_eq!(error.code().text(), "ACC_ADM_SECOND_APPROVER_REQUIRED");
    let error = block_on(registry.activate(&version, &publication, &alice)).unwrap_err();
    assert_eq!(error, ModelRegistryError::SecondApproverRequired);
    let partner_alice = administrator("partner", "alice");
    let approved = block_on(registry.approve(&version, &partner_alice)).unwrap();
    assert_eq!(approved.proposed_by, Some(alice.clone()));
    assert_eq!(approved.approved_by, Some(partner_alice));
    block_on(registry.activate(&version, &publication, &alice)).unwrap();
}

#[test]
fn adm_3_4_without_the_second_approver_rule_activation_needs_no_proposal() {
    let Some(publication) = publication(FIRST) else {
        return;
    };
    let replica = replica(&Shared::default(), &clock(), SecondApprover::NotRequired);
    let version = replica.register(FIRST, &publication);
    let alice = administrator("company", "alice");
    let activated = block_on(replica.registry.activate(&version, &publication, &alice)).unwrap();
    assert_eq!(activated.activations.len(), 1);
}

#[test]
fn adm_3_4_the_checks_of_an_activation_come_in_order() {
    let (Some(valid), Some(other)) = (
        publication(FIRST),
        publication("cat-state-other-schema-001"),
    ) else {
        return;
    };
    let replica = replica(&Shared::default(), &clock(), SecondApprover::Required);
    let version = replica.register("cat-state-other-schema-001", &valid);
    let alice = administrator("company", "alice");
    let registry = &replica.registry;
    let error = block_on(registry.activate(&version, &PublicationState::None, &alice));
    assert_eq!(error.unwrap_err(), ModelRegistryError::NoDataPublication);
    let error = block_on(registry.activate(&version, &other, &alice)).unwrap_err();
    assert!(
        matches!(error, ModelRegistryError::Incompatible(_)),
        "{error:?}"
    );
    let error = block_on(registry.activate(&version, &valid, &alice)).unwrap_err();
    assert_eq!(error, ModelRegistryError::SecondApproverRequired);
}

#[test]
fn adm_3_4_activating_a_version_clears_the_proposals_of_the_others() {
    let Some(publication) = publication(FIRST) else {
        return;
    };
    let replica = replica(&Shared::default(), &clock(), SecondApprover::Required);
    let (first, second) = (
        replica.register(FIRST, &publication),
        replica.register(SECOND, &publication),
    );
    let alice = administrator("company", "alice");
    let bob = administrator("company", "bob");
    let registry = &replica.registry;
    for version in [&first, &second] {
        block_on(registry.propose(version, &alice)).unwrap();
        block_on(registry.approve(version, &bob)).unwrap();
    }
    let activated = block_on(registry.activate(&first, &publication, &alice)).unwrap();
    assert_eq!(activated.proposed_by, Some(alice.clone()));
    assert_eq!(activated.approved_by, Some(bob.clone()));
    let cleared = block_on(registry.entry(&second, &alice)).unwrap();
    assert_eq!((cleared.proposed_by, cleared.approved_by), (None, None));
    let error = block_on(registry.activate(&second, &publication, &alice)).unwrap_err();
    assert_eq!(error, ModelRegistryError::SecondApproverRequired);
    let error = block_on(registry.approve(&second, &bob)).unwrap_err();
    assert_eq!(error, ModelRegistryError::NotProposed);
}

#[test]
fn adm_3_4_a_new_proposal_clears_the_earlier_approval() {
    let Some(publication) = publication(FIRST) else {
        return;
    };
    let replica = replica(&Shared::default(), &clock(), SecondApprover::Required);
    let version = replica.register(FIRST, &publication);
    let alice = administrator("company", "alice");
    let bob = administrator("company", "bob");
    let registry = &replica.registry;
    block_on(registry.propose(&version, &alice)).unwrap();
    block_on(registry.approve(&version, &bob)).unwrap();
    let proposed = block_on(registry.propose(&version, &bob)).unwrap();
    assert_eq!(proposed.proposed_by, Some(bob.clone()));
    assert_eq!(proposed.approved_by, None);
    let error = block_on(registry.activate(&version, &publication, &alice)).unwrap_err();
    assert_eq!(error, ModelRegistryError::SecondApproverRequired);
}

#[test]
fn adm_3_4_activating_the_active_version_changes_nothing() {
    let Some(publication) = publication(FIRST) else {
        return;
    };
    let store = Shared::default();
    let clock = clock();
    let replica = replica(&store, &clock, SecondApprover::NotRequired);
    let version = replica.register(FIRST, &publication);
    let alice = administrator("company", "alice");
    let activated = block_on(replica.registry.activate(&version, &publication, &alice)).unwrap();
    let writes = store.0.writes.load(Ordering::SeqCst);
    clock.advance(Duration::from_secs(1));
    let again = block_on(
        replica
            .registry
            .activate(&version, &PublicationState::None, &alice),
    );
    assert_eq!(again.unwrap(), activated);
    assert_eq!(store.0.writes.load(Ordering::SeqCst), writes);
}

#[test]
fn ses_6_7_a_version_activated_then_replaced_stays_readable_by_version() {
    let (Some(publication), Some(first_model), Some(second_model)) =
        (publication(FIRST), model(FIRST), model(SECOND))
    else {
        return;
    };
    let store = Shared::default();
    let clock = clock();
    let replica = replica(&store, &clock, SecondApprover::NotRequired);
    let first = replica.register(FIRST, &publication);
    let second = replica.register(SECOND, &publication);
    let third = replica.register(THIRD, &publication);
    let alice = administrator("company", "alice");
    block_on(replica.registry.activate(&first, &publication, &alice)).unwrap();
    block_on(replica.registry.activate(&second, &publication, &alice)).unwrap();
    let restarted = self::replica(&store, &clock, SecondApprover::NotRequired);
    for registry in [&replica.registry, &restarted.registry] {
        assert_eq!(
            block_on(registry.model_content(&first)).unwrap(),
            first_model
        );
        assert_eq!(
            block_on(registry.model_content(&second)).unwrap(),
            second_model
        );
        assert_eq!(
            block_on(registry.model_content(&third)).unwrap(),
            model(THIRD).unwrap()
        );
        assert_eq!(
            block_on(registry.model_content(&unknown())),
            Err(ModelRegistryError::NotFound)
        );
    }
}

#[test]
fn dis_8_3a_the_active_model_knows_the_one_active_immediately_before_it() {
    let Some(publication) = publication(FIRST) else {
        return;
    };
    let store = Shared::default();
    let clock = clock();
    let writer = replica(&store, &clock, SecondApprover::NotRequired);
    let reader = replica(&store, &clock, SecondApprover::NotRequired);
    let versions = [FIRST, SECOND, THIRD].map(|name| writer.register(name, &publication));
    let [first, second, third] = &versions;
    let alice = administrator("company", "alice");
    // An activation of the active version changes nothing; one of an older version is a new one.
    let activations = [
        (first, None),
        (second, Some(first)),
        (second, Some(first)),
        (third, Some(second)),
        (first, Some(third)),
    ];
    for (version, previous) in activations {
        block_on(writer.registry.activate(version, &publication, &alice)).unwrap();
        clock.advance(REREAD_INTERVAL);
        for registry in [&writer.registry, &reader.registry] {
            let state = block_on(registry.active()).unwrap();
            let active = state.require().unwrap();
            assert_eq!((active.version(), active.previous()), (version, previous));
        }
    }
}

/// Runs `one` and `two` together, polling each until both are done.
async fn join<A: Future, B: Future>(one: A, two: B) -> (A::Output, B::Output) {
    let (mut one, mut two) = (pin!(one), pin!(two));
    let (mut first, mut second) = (None, None);
    poll_fn(|context| {
        if first.is_none()
            && let Poll::Ready(output) = one.as_mut().poll(context)
        {
            first = Some(output);
        }
        if second.is_none()
            && let Poll::Ready(output) = two.as_mut().poll(context)
        {
            second = Some(output);
        }
        if first.is_some() && second.is_some() {
            Poll::Ready(())
        } else {
            Poll::Pending
        }
    })
    .await;
    (first.unwrap(), second.unwrap())
}

fn concurrent_activations(
    store: &Shared,
    first: &Replica,
    second: &Replica,
    versions: [&ModelVersion; 2],
    publication: &PublicationState,
) -> [Result<(), ModelRegistryError>; 2] {
    store.0.set_gate(Some("models/active"), 2);
    let alice = administrator("company", "alice");
    let (one, two) = block_on(join(
        first.registry.activate(versions[0], publication, &alice),
        second.registry.activate(versions[1], publication, &alice),
    ));
    store.0.set_gate(None, 0);
    [one.map(|_| ()), two.map(|_| ())]
}

#[test]
fn adm_3_5_of_two_concurrent_activations_exactly_one_wins() {
    let Some(publication) = publication(FIRST) else {
        return;
    };
    let store = Shared::default();
    let clock = clock();
    let first = replica(&store, &clock, SecondApprover::NotRequired);
    let second = replica(&store, &clock, SecondApprover::NotRequired);
    let versions = [
        first.register(FIRST, &publication),
        first.register(SECOND, &publication),
        first.register(THIRD, &publication),
    ];
    let alice = administrator("company", "alice");
    for round in 0..2 {
        let state = block_on(first.registry.active()).unwrap();
        let active = state.require().ok().map(|model| model.version().clone());
        let pair: Vec<&ModelVersion> = versions
            .iter()
            .filter(|version| Some(*version) != active.as_ref())
            .take(2)
            .collect();
        let outcomes =
            concurrent_activations(&store, &first, &second, [pair[0], pair[1]], &publication);
        let won: Vec<_> = outcomes.iter().filter(|outcome| outcome.is_ok()).collect();
        assert_eq!(won.len(), 1, "{outcomes:?}");
        let lost = outcomes.iter().find_map(|outcome| outcome.clone().err());
        assert_eq!(lost, Some(ModelRegistryError::ActivationConflict));
        assert_eq!(
            lost.unwrap().code().text(),
            "ACC_ADM_MODEL_ACTIVATION_CONFLICT"
        );
        let activations: usize = block_on(first.registry.list(&alice))
            .unwrap()
            .iter()
            .map(|entry| entry.activations.len())
            .sum();
        assert_eq!(activations, round + 1);
        clock.advance(Duration::from_secs(5));
    }
}

#[test]
fn adm_3_5_a_replica_reads_the_pointer_again_at_most_every_5_seconds() {
    let Some(publication) = publication(FIRST) else {
        return;
    };
    let store = Shared::default();
    let clock = clock();
    let first = replica(&store, &clock, SecondApprover::NotRequired);
    let second = replica(&store, &clock, SecondApprover::NotRequired);
    let version = first.register(FIRST, &publication);
    assert_eq!(REREAD_INTERVAL, Duration::from_secs(5));
    assert_eq!(
        block_on(second.registry.active()).unwrap(),
        ActiveModelState::None
    );
    let alice = administrator("company", "alice");
    block_on(first.registry.activate(&version, &publication, &alice)).unwrap();
    let seen = block_on(first.registry.active()).unwrap();
    assert_eq!(seen.require().unwrap().version(), &version);
    clock.advance(Duration::from_millis(4_999));
    assert_eq!(
        block_on(second.registry.active()).unwrap(),
        ActiveModelState::None
    );
    clock.advance(Duration::from_millis(1));
    let state = block_on(second.registry.active()).unwrap();
    let active = state.require().unwrap();
    assert_eq!(active.version(), &version);
    assert_eq!(active.content(), model(FIRST).unwrap());
    assert_eq!(
        active.activated_at(),
        UtcTimestamp::from_unix_nanoseconds(NOW)
    );
}

#[test]
fn adm_3_5_a_reader_sees_the_complete_previous_or_new_model() {
    let Some(publication) = publication(FIRST) else {
        return;
    };
    let store = Shared::default();
    let clock = clock();
    let writer = replica(&store, &clock, SecondApprover::NotRequired);
    let (first, second) = (
        writer.register(FIRST, &publication),
        writer.register(SECOND, &publication),
    );
    let alice = administrator("company", "alice");
    for (version, name) in [(&first, FIRST), (&second, SECOND)] {
        block_on(writer.registry.activate(version, &publication, &alice)).unwrap();
        let reader = replica(&store, &clock, SecondApprover::NotRequired);
        let state = block_on(reader.registry.active()).unwrap();
        let active = state.require().unwrap();
        assert_eq!(active.version(), version);
        assert_eq!(active.content(), model(name).unwrap());
        clock.advance(Duration::from_secs(1));
    }
}

#[test]
fn adm_10_9_every_object_of_the_registry_has_its_form_and_a_changed_one_has_not() {
    let Some(publication) = publication(FIRST) else {
        return;
    };
    let store = Shared::default();
    let replica = replica(&store, &clock(), SecondApprover::Required);
    let version = replica.register(FIRST, &publication);
    let (alice, bob) = (
        administrator("company", "alice"),
        administrator("company", "bob"),
    );
    let registry = &replica.registry;
    block_on(registry.propose(&version, &alice)).unwrap();
    block_on(registry.approve(&version, &bob)).unwrap();
    block_on(registry.activate(&version, &publication, &alice)).unwrap();
    let keys = store.0.keys();
    assert_eq!(keys.len(), 4, "{keys:?}");
    for name in keys {
        let content = store.0.bytes(&name).unwrap();
        let form = |name: &str, bytes: &[u8]| model_form(&ObjectKey::new(name).unwrap(), bytes);
        assert_eq!(form(&name, &content), ObjectForm::Valid, "{name}");
        assert_eq!(form(&name, b"\xff"), ObjectForm::Invalid, "{name}");
        let renamed = format!("{name}.part");
        assert_eq!(form(&renamed, &content), ObjectForm::Invalid, "{renamed}");
    }
    let other = ObjectKey::new("receipts/other").unwrap();
    assert_eq!(model_form(&other, b"{}"), ObjectForm::Undefined);
}
