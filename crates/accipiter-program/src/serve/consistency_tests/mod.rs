//! The consistency suite of 0.4.0, the gate of RDM-3: test cases 15 to 20 of
//! `spec/engineering/testing.md` (TST-2.8, TST-2.8a). They check SES-1.3, SES-6.1, SES-6.4,
//! SES-6.5, SES-6.6 and REC-5.1 end to end.
//!
//! Each case runs against the real S3-compatible server of TST-3.6, which holds the Mergus
//! catalog of the run (`[mergus]`) and the durable place of every replica, and against the real
//! `DuckDB` worker processes, which read a local `DuckLake` catalog the case creates. Each
//! replica is wired as `serve` wires it ([`replica`]), with its own injected clock: the case
//! advances that clock and the production adopter then reads the pointer, as it is due
//! (SES-6.1); no case waits on wall time. Every row of a publication's data names that
//! publication in the status of its orders, and each case asserts the publication of every row
//! returned and the `manifest_id` of each receipt.
//!
//! Each case runs twice, without the result cache and with it. The cases on local disk ([`local`]) need no server. The others need it, so they are ignored by `cargo test` and run by
//! `just object-storage`. They run one at a time, because the replicas of every run share the
//! active model of the durable bucket (ADM-3.4).

mod cached;
mod documents;
mod freezing;
mod jobs;
mod local;
mod observe;
mod quota;
mod replica;
mod run;
mod settings;
mod stored_results;
mod stores;
mod upstream;

use std::cell::{Cell, RefCell};
use std::future::{Future, poll_fn};
use std::pin::Pin;
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::task::{Poll, Waker};

use observe::{Answer, ask};
use replica::Replica;
use run::{Kind, Run, read_pointer};

/// The publications of a case, in the order they are published.
const P1: &str = "1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a";
const P2: &str = "2b2b2b2b2b2b2b2b2b2b2b2b2b2b2b2b";
const P3: &str = "3c3c3c3c3c3c3c3c3c3c3c3c3c3c3c3c";
const P4: &str = "4d4d4d4d4d4d4d4d4d4d4d4d4d4d4d4d";

/// How many answers naming the later publication each replica of case 17 gives after the move.
const ANSWERS_AFTER_THE_MOVE: usize = 3;
/// The most requests a replica of case 17 makes before the case fails.
const MOST_REQUESTS: usize = 1_000;

/// Held by the case that runs.
static ONE_AT_A_TIME: Mutex<()> = Mutex::new(());

fn one_at_a_time() -> MutexGuard<'static, ()> {
    ONE_AT_A_TIME.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Two runs, one after the other, without the result cache and with it (TST-2.8a): the pointer of
/// each names `P1`, with the conformance model active. None when an input is absent outside CI.
fn runs_on_p1(name: &str) -> impl Iterator<Item = Run> {
    [false, true].into_iter().filter_map(move |cached| {
        let run = Run::new(name, &[P1, P2, P3])?.cached(cached);
        run.publish(P1, Kind::Valid);
        run.activate_model(P1);
        Some(run)
    })
}

#[test]
#[ignore = "needs the S3-compatible server of `just object-storage`"]
fn tst_2_8_case_15_a_ticket_keeps_p1_after_p2_is_adopted() {
    let _turn = one_at_a_time();
    for run in runs_on_p1("case-15") {
        let replica = run.replica("replica");
        run.ask(&replica, None).assert_only(P1, "before the move");
        let ticket = run.open_session(&replica);
        run.publish(P2, Kind::Valid);
        run.read_pointer(&replica);
        run.ask(&replica, Some(&ticket))
            .assert_only(P1, "with the ticket");
        run.ask(&replica, None).assert_only(P2, "without a ticket");
        assert_eq!(run.events.alarms(), Vec::<String>::new());
    }
}

#[test]
#[ignore = "needs the S3-compatible server of `just object-storage`"]
fn tst_2_8_case_16_the_ticket_reads_p1_on_a_replica_that_never_served_it() {
    let _turn = one_at_a_time();
    for run in runs_on_p1("case-16") {
        let first = run.replica("first");
        let ticket = run.open_session(&first);
        run.publish(P2, Kind::Valid);
        run.read_pointer(&first);
        let second = run.replica("second");
        run.ask(&second, Some(&ticket))
            .assert_only(P1, "the ticket on the second replica");
        run.ask(&second, None)
            .assert_only(P2, "the second replica offers P2");
        assert_eq!(run.events.alarms(), Vec::<String>::new());
    }
}

#[test]
#[ignore = "needs the S3-compatible server of `just object-storage`"]
fn tst_2_8_case_17_requests_on_two_replicas_never_mix_publications_while_the_pointer_moves() {
    let _turn = one_at_a_time();
    for run in runs_on_p1("case-17") {
        let replicas = [run.replica("first"), run.replica("second")];
        let started = Started::default();
        let answers = run.events.watch(|| {
            run.runtime.block_on(together(vec![
                Box::pin(requests_without_pause(&replicas[0], &started)),
                Box::pin(requests_without_pause(&replicas[1], &started)),
                Box::pin(async {
                    started.all(replicas.len()).await;
                    run.published(P2, Kind::Valid).await;
                    for replica in &replicas {
                        read_pointer(replica).await;
                    }
                    Vec::new()
                }),
            ]))
        });
        for answers in &answers[..replicas.len()] {
            let named: Vec<&str> = answers.iter().map(Answer::publication).collect();
            assert_eq!(named.first(), Some(&P1), "the first answer reads P1");
            assert_eq!(named.last(), Some(&P2), "the last answer reads P2");
            assert!(
                named.is_sorted(),
                "once P2 is offered, P1 is not: {named:?}"
            );
        }
        assert_eq!(run.events.alarms(), Vec::<String>::new());
    }
}

/// The replicas of case 17 that have answered once, and the task that waits for them.
#[derive(Default)]
struct Started {
    answered: Cell<usize>,
    waiting: RefCell<Option<Waker>>,
}

impl Started {
    /// Counts one more replica that answered.
    fn one(&self) {
        self.answered.set(self.answered.get() + 1);
        if let Some(waiting) = self.waiting.borrow_mut().take() {
            waiting.wake();
        }
    }

    /// Completes once `replicas` replicas have answered.
    async fn all(&self, replicas: usize) {
        poll_fn(|context| {
            if self.answered.get() >= replicas {
                return Poll::Ready(());
            }
            *self.waiting.borrow_mut() = Some(context.waker().clone());
            Poll::Pending
        })
        .await;
    }
}

/// The requests of one replica of case 17, or the move of the pointer.
type Requests<'a> = Pin<Box<dyn Future<Output = Vec<Answer>> + 'a>>;

/// Polls `requests` together on the calling task until each one is complete, and returns their
/// answers in order.
async fn together(mut requests: Vec<Requests<'_>>) -> Vec<Vec<Answer>> {
    let mut answers: Vec<Option<Vec<Answer>>> = requests.iter().map(|_| None).collect();
    poll_fn(|context| {
        for (request, answer) in requests.iter_mut().zip(&mut answers) {
            if answer.is_none()
                && let Poll::Ready(ready) = request.as_mut().poll(context)
            {
                *answer = Some(ready);
            }
        }
        if answers.iter().all(Option::is_some) {
            Poll::Ready(answers.iter_mut().filter_map(Option::take).collect())
        } else {
            Poll::Pending
        }
    })
    .await
}

/// Asks on `replica`, one request right after another, counting it in `started` after its
/// first answer, until [`ANSWERS_AFTER_THE_MOVE`] answers name `P2`.
async fn requests_without_pause(replica: &Replica, started: &Started) -> Vec<Answer> {
    let mut answers: Vec<Answer> = Vec::new();
    while answers
        .iter()
        .filter(|answer| answer.manifest_id == P2)
        .count()
        < ANSWERS_AFTER_THE_MOVE
    {
        assert!(answers.len() < MOST_REQUESTS, "P2 is never served");
        answers.push(ask(&replica.path, None).await);
        if answers.len() == 1 {
            started.one();
        }
    }
    answers
}

#[test]
#[ignore = "needs the S3-compatible server of `just object-storage`"]
fn tst_2_8_case_18_a_manifest_that_fails_its_contract_is_not_adopted() {
    let _turn = one_at_a_time();
    for run in runs_on_p1("case-18") {
        let replica = run.replica("replica");
        let ticket = run.open_session(&replica);
        run.publish(P2, Kind::ContractInvalid);
        run.read_pointer(&replica);
        run.ask(&replica, Some(&ticket))
            .assert_only(P1, "with the ticket");
        run.ask(&replica, None).assert_only(P1, "without a ticket");
        assert_eq!(run.events.alarms(), ["publication_rejected"]);
        assert_eq!(run.system_actions(&replica), ["publication_rejected"]);
        run.publish(P3, Kind::Valid);
        run.read_pointer(&replica);
        run.ask(&replica, None)
            .assert_only(P3, "P3 is adopted at the following read");
        run.ask(&replica, Some(&ticket))
            .assert_only(P1, "the ticket after P3");
        assert_eq!(run.events.alarms(), ["publication_rejected"]);
        assert_eq!(run.system_actions(&replica), ["publication_rejected"]);
    }
}

#[test]
#[ignore = "needs the S3-compatible server of `just object-storage`"]
fn tst_2_8_case_19_a_publication_that_breaks_the_active_model_is_not_adopted() {
    let _turn = one_at_a_time();
    for run in runs_on_p1("case-19") {
        let replica = run.replica("replica");
        run.publish(P2, Kind::ModelIncompatible);
        run.read_pointer(&replica);
        run.ask(&replica, None)
            .assert_only(P1, "the active model breaks on P2");
        assert_eq!(run.events.alarms(), ["model_incompatible"]);
        assert_eq!(run.system_actions(&replica), ["publication_rejected"]);
    }
}

#[test]
#[ignore = "needs the S3-compatible server of `just object-storage`"]
fn tst_2_8_case_20_the_ticket_reads_p1_after_the_replica_restarts() {
    let _turn = one_at_a_time();
    for run in runs_on_p1("case-20") {
        let replica = run.replica("replica");
        let ticket = run.open_session(&replica);
        run.publish(P2, Kind::Valid);
        run.read_pointer(&replica);
        run.ask(&replica, None)
            .assert_only(P2, "P2 is adopted before the restart");
        drop(replica);
        let restarted = run.replica("restarted");
        run.ask(&restarted, Some(&ticket))
            .assert_only(P1, "the ticket after the restart");
        assert_eq!(run.events.alarms(), Vec::<String>::new());
    }
}
