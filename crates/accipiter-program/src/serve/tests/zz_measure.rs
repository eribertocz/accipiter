//! Temporary measurements of issue 326: where the start time of a serve goes. Each line goes
//! straight to the standard error, which the test harness does not capture.

use std::io::Write as _;
use std::num::{NonZeroU32, NonZeroUsize};
use std::path::Path;
use std::process::{Command, Stdio};
use std::sync::Arc;
use std::time::Duration;

use accipiter_core::{Clock, SystemClock};
use accipiter_executor_duckdb::{
    InProcessEngine, LaneResources, PoolDeclaration, Recycling, TimeZoneReading, WorkerPool,
    read_time_zone_names,
};
use accipiter_storage::PlatformDirectoryCheck;

use super::end_to_end::{Replica, serving};
use super::private_directory;

/// Writes one measurement line.
pub(super) fn line(text: &str) {
    let _ = writeln!(std::io::stderr(), "measure-326 {text}");
}

/// Runs `work` and writes how long it took under `name`.
pub(super) fn timed<T>(name: &str, work: impl FnOnce() -> T) -> T {
    let clock = SystemClock::new();
    let start = clock.now_monotonic();
    let value = work();
    let elapsed = clock.now_monotonic().duration_since(start);
    line(&format!("{name} {} ms", elapsed.as_millis()));
    value
}

fn resources() -> LaneResources {
    LaneResources::new(4 << 30, NonZeroU32::new(4).unwrap(), 8 << 30)
}

fn reading(worker: &Path, root: &Path) -> TimeZoneReading {
    TimeZoneReading {
        program: worker.to_path_buf(),
        resources: resources(),
        temporary_root: root.to_path_buf(),
        timeout: Duration::from_secs(120),
    }
}

fn pool(worker: &Path, root: &Path, workers: usize, recycling: Recycling) {
    let clock: Arc<dyn Clock> = Arc::new(SystemClock::new());
    let declaration = PoolDeclaration {
        program: worker.to_path_buf(),
        workers: NonZeroUsize::new(workers).unwrap(),
        resources: resources(),
        temporary_root: root.to_path_buf(),
        source_locations: Vec::new(),
        recycling,
        cancel_grace: Duration::from_secs(5),
    };
    let pool = timed(&format!("pool-start workers={workers}"), || {
        WorkerPool::start(declaration, &PlatformDirectoryCheck, clock).unwrap()
    });
    timed(&format!("pool-stop workers={workers}"), || drop(pool));
}

/// The parts of one start, each alone.
fn parts(worker: &Path, root: &Path, clock: &Arc<dyn Clock>, recycling: Recycling) {
    for round in 0..3 {
        timed(&format!("alone exec-only round={round}"), || {
            Command::new(worker)
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .status()
                .unwrap()
        });
    }
    for round in 0..2 {
        // What a worker process does with its two embedded extensions before loading them:
        // write, read back and hash about 55 MB each.
        let bytes = vec![7_u8; 55 << 20];
        timed(
            &format!("alone write-read-hash-2x55MB round={round}"),
            || {
                for name in ["a", "b"] {
                    let path = root.join(format!("copy-{round}-{name}"));
                    std::fs::write(&path, &bytes).unwrap();
                    let read = std::fs::read(&path).unwrap();
                    let _ = aws_lc_rs::digest::digest(&aws_lc_rs::digest::SHA256, &read);
                }
            },
        );
    }
    for round in 0..2 {
        let engine = timed(
            &format!("alone in-process-engine-open round={round}"),
            || {
                InProcessEngine::start(
                    resources(),
                    root,
                    Vec::new(),
                    &PlatformDirectoryCheck,
                    Arc::clone(clock),
                )
                .unwrap()
            },
        );
        drop(engine);
    }
    for round in 0..3 {
        timed(&format!("alone time-zone-process round={round}"), || {
            read_time_zone_names(&reading(worker, root), &PlatformDirectoryCheck, clock).unwrap()
        });
    }
    pool(worker, root, 1, recycling);
    pool(worker, root, 4, recycling);
}

/// Four worker processes started at once.
fn at_once(worker: &Path, root: &Path, clock: &Arc<dyn Clock>) {
    timed("four-at-once time-zone-process", || {
        let threads: Vec<_> = (0..4)
            .map(|number| {
                let (worker, clock) = (worker.to_path_buf(), Arc::clone(clock));
                let root = private_directory(root, &format!("at-once-{number}"));
                std::thread::spawn(move || {
                    timed(&format!("four-at-once one={number}"), || {
                        read_time_zone_names(
                            &reading(&worker, &root),
                            &PlatformDirectoryCheck,
                            &clock,
                        )
                        .unwrap()
                    });
                })
            })
            .collect();
        for thread in threads {
            thread.join().unwrap();
        }
    });
}

#[test]
fn cin_3_3_measure_where_the_start_of_a_serve_goes() {
    let Some((configuration, publications, worker)) = serving("measure") else {
        return;
    };
    let clock: Arc<dyn Clock> = Arc::new(SystemClock::new());
    let root = private_directory(
        &std::env::temp_dir(),
        &format!("m326-{}", std::process::id()),
    );
    line(&format!(
        "worker-binary {} bytes",
        std::fs::metadata(&worker).unwrap().len()
    ));
    parts(&worker, &root, &clock, configuration.executor.recycling());
    at_once(&worker, &root, &clock);
    let (mut one, publications_one, _) = serving("measure-one").unwrap();
    one.startup.workers = NonZeroUsize::new(1).unwrap();
    let replica = timed("alone replica-start workers=4", || {
        Replica::start(configuration, publications, worker.clone())
    });
    replica.stop();
    let replica = timed("alone replica-start workers=1", || {
        Replica::start(one, publications_one, worker)
    });
    replica.stop();
    let _ = std::fs::remove_dir_all(&root);
}
