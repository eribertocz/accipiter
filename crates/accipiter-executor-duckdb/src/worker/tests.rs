//! EXD-1.4, EXD-2.2, EXD-3 and EXD-6.3 on the loop of a worker process, served in this process
//! over pipes. The tests of `accipiter-worker` run it in a process of its own.

use std::fs;
use std::io::{Cursor, PipeReader, PipeWriter, pipe};
use std::num::NonZeroU32;
use std::path::{Path, PathBuf};
use std::thread::{JoinHandle, spawn};

use super::*;
use crate::engine::EXPECTED_ENGINE_VERSION;
use crate::messages::{EffectiveLimits, StartOrder};
use crate::preparation::{LaneResources, Preparation};
use crate::publication::PublicationSources;

/// A directory of a test, removed when it is dropped: each holds the extensions of an engine.
struct Directory(PathBuf);

impl Drop for Directory {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

/// An empty directory of its own for the test `test`.
fn directory(test: &str) -> Directory {
    let path = std::env::temp_dir().join(format!("accipiter-worker-{}-{test}", std::process::id()));
    let _ = fs::remove_dir_all(&path);
    fs::create_dir_all(&path).unwrap();
    Directory(path)
}

/// The order to start an engine of `version` with the temporary directory `temporary`.
fn start(version: &str, temporary: &Path, extensions: &Path) -> Order {
    Order::Start(StartOrder {
        expected_engine_version: version.to_owned(),
        preparation: Preparation::new(
            LaneResources::new(256 << 20, NonZeroU32::new(1).unwrap(), 64 << 20),
            temporary.to_owned(),
            extensions.to_owned(),
            Vec::new(),
        ),
    })
}

fn query(sql: &str) -> Order {
    Order::Query(WorkerQuery {
        sql: sql.to_owned(),
        parameters: Vec::new(),
        limits: EffectiveLimits {
            timeout_ms: 30_000,
            max_rows: 1_000_000,
            max_result_bytes: 512 << 20,
            memory_bytes: 256 << 20,
        },
        publication: PublicationSources {
            publication: "publication-7".to_owned(),
            databases: Vec::new(),
            catalogs: Vec::new(),
            default_database: None,
        },
    })
}

/// How a worker given only `order` ends, and its answer.
fn served(order: &Order) -> (WorkerExit, Option<Frame<Report>>) {
    let (mut input, mut output) = (Vec::new(), Vec::new());
    write_message(&mut input, order).unwrap();
    let exit = serve(&mut Cursor::new(input), &mut output);
    (exit, read_frame(&mut Cursor::new(output)).unwrap())
}

/// A worker that serves in a thread of this process.
struct Served {
    orders: PipeWriter,
    reports: PipeReader,
    exit: JoinHandle<WorkerExit>,
    /// Its temporary directory and that of its extensions.
    directories: [Directory; 2],
}

impl Served {
    /// A worker whose engine is prepared, for the test `test`.
    fn started(test: &str) -> Self {
        let (mut input, orders) = pipe().unwrap();
        let (reports, mut output) = pipe().unwrap();
        let exit = spawn(move || serve(&mut input, &mut output));
        let directories = [directory(test), directory(&format!("{test}-extensions"))];
        let [temporary, extensions] = &directories;
        let order = start(EXPECTED_ENGINE_VERSION, &temporary.0, &extensions.0);
        let mut worker = Self {
            orders,
            reports,
            exit,
            directories,
        };
        worker.order(&order);
        let Frame::Message(Report::Started(started)) = worker.report() else {
            panic!("the worker starts");
        };
        assert_eq!(started.engine_version, EXPECTED_ENGINE_VERSION);
        worker
    }

    fn order(&mut self, order: &Order) {
        write_message(&mut self.orders, order).unwrap();
    }

    fn report(&mut self) -> Frame<Report> {
        read_frame(&mut self.reports).unwrap().unwrap()
    }

    /// Closes the channel and returns how the worker ended.
    fn close(self) -> WorkerExit {
        let Self {
            orders,
            exit,
            directories: _held,
            ..
        } = self;
        drop(orders);
        exit.join().unwrap()
    }
}

#[test]
fn exd_2_2_another_engine_version_is_refused() {
    let (temporary, extensions) = (directory("version"), directory("version-extensions"));
    let order = start("v0.0.1", &temporary.0, &extensions.0);
    let (exit, answer) = served(&order);
    assert_eq!(exit, WorkerExit::Refused(StartRefusal::EngineVersion));
    assert_eq!(exit.status(), 2);
    assert!(matches!(
        answer,
        Some(Frame::Message(Report::Refused(StartRefusal::EngineVersion)))
    ));
}

#[test]
fn exd_3_an_engine_that_cannot_be_prepared_is_refused() {
    let present = directory("prepared");
    let missing = present.0.join("missing");
    for (temporary, extensions) in [(&missing, &present.0), (&present.0, &missing)] {
        let (exit, answer) = served(&start(EXPECTED_ENGINE_VERSION, temporary, extensions));
        assert_eq!(exit, WorkerExit::Refused(StartRefusal::Preparation));
        assert!(matches!(
            answer,
            Some(Frame::Message(Report::Refused(StartRefusal::Preparation)))
        ));
    }
}

#[test]
fn exd_1_4_a_worker_whose_first_message_is_no_start_order_ends() {
    let (exit, answer) = served(&Order::Cancel);
    assert_eq!(exit, WorkerExit::ChannelBroken);
    assert_eq!(exit.status(), 3);
    assert!(answer.is_none());
}

#[test]
fn exd_1_4_an_order_the_protocol_does_not_allow_ends_the_worker() {
    let mut worker = Served::started("second-start");
    let second = directory("second");
    worker.order(&start(EXPECTED_ENGINE_VERSION, &second.0, &second.0));
    assert_eq!(worker.close(), WorkerExit::ChannelBroken);
}

#[test]
fn exd_1_4_a_worker_that_cannot_answer_ends() {
    let mut worker = Served::started("unanswered");
    worker.order(&query("SELECT 1 AS n"));
    let Served {
        mut orders,
        mut reports,
        exit,
        directories: _held,
    } = worker;
    assert!(matches!(
        read_frame::<Report>(&mut reports).unwrap(),
        Some(Frame::Batch(_))
    ));
    drop(reports);
    write_message(&mut orders, &Order::TimeZoneNames).unwrap();
    drop(orders);
    assert_eq!(exit.join().unwrap(), WorkerExit::ChannelBroken);
}

#[test]
fn exd_6_3_a_cancellation_interrupts_the_query_that_runs_and_nothing_else() {
    let mut worker = Served::started("cancelled");
    // No query runs: the worker keeps serving.
    worker.order(&Order::Cancel);
    // The query produces batches without end, so it still runs after its first batch.
    worker.order(&query("SELECT range AS n FROM range(1000000000000)"));
    assert!(matches!(worker.report(), Frame::Batch(_)));
    worker.order(&Order::Cancel);
    let end = loop {
        if let Frame::Message(end) = worker.report() {
            break end;
        }
    };
    assert_eq!(end, Report::Failed(QueryFailure::Interrupted));
    worker.order(&Order::TimeZoneNames);
    let Frame::Message(Report::TimeZoneNames(names)) = worker.report() else {
        panic!("the names");
    };
    assert!(names.iter().any(|name| name == "Europe/Madrid"));
    let exit = worker.close();
    assert_eq!((exit, exit.status()), (WorkerExit::Closed, 0));
}
