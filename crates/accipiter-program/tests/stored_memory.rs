//! The memory of the main process while results larger than its margin go to the work place and come
//! back: an export, a set of pages and a batch (JOB-5.2a, JOB-1.4a), over a real worker process, the
//! real door and a work place on disk.

#![cfg(test)]
#![cfg(target_os = "linux")]

mod cache_support;
mod common;
mod discover_support;
mod isolation_support;
mod lanes_support;
mod session_pin_support;

use std::io::{Read as _, Write as _};
use std::net::TcpStream;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread;
use std::time::Duration;

use accipiter_core::{BatchSettings, ExportSettings, JobSettings, JobTimes, PageSettings};
use accipiter_ports::ByteSize;
use common::served::Stopwatch;
use isolation_support::exchanges::Call;
use isolation_support::lake::{Fixture, ISOLATION, Published, Relation};
use isolation_support::{Clients, Replica};
use lanes_support::{replica_for, settings};
use serde_json::{Value, json};

/// Pages whose text is as much as the test asks, from little data.
const PAGES: Fixture = Fixture {
    name: "pages",
    relations: &[
        Relation {
            name: "public.pages",
            columns: &[("page_id", "INTEGER"), ("document_id", "INTEGER")],
            published: Published::Pinned,
        },
        Relation {
            name: "public.documents",
            columns: &[("document_id", "INTEGER"), ("body", "VARCHAR")],
            published: Published::Pinned,
        },
    ],
    ..ISOLATION
};

/// 512 MiB of text, of 4 KiB a page.
const EVERY_PAGE: u32 = 128 << 10;
const TEXT: u64 = 512 << 20;

/// What the main process may take for it: the batches in flight, of 8 MiB each with rows as long as
/// these, a part and its sealed copy, a group of rows and what the allocator keeps. It does not
/// depend on the size of the result: twice the text takes the same.
const MARGIN: u64 = 384 << 20;

/// The longest wait for what must happen.
const PATIENCE: Duration = Duration::from_mins(2);

/// The jobs of the replica, which stores up to 4 GiB.
fn jobs() -> JobSettings {
    JobSettings {
        result_ttl: Duration::from_hours(1),
        max_concurrent_per_user: 1,
        max_stored_bytes_per_user: 4 << 30,
        max_stored_bytes_total: 4 << 30,
        requeue_on_interruption: 1,
        status_wait_max: Duration::from_secs(30),
        workers: 1,
        queue_length: 10,
        queue_wait: PATIENCE,
        exports: ExportSettings {
            parquet: true,
            arrow: true,
            max_rows: 1 << 21,
            max_bytes: 4 << 30,
            file_ttl: Duration::from_hours(1),
        },
        pages: PageSettings {
            max_page_rows: 1 << 10,
            idle_ttl: Duration::from_mins(30),
            max_ttl: Duration::from_hours(4),
        },
        batches: BatchSettings::default(),
        one_replica: true,
        times: JobTimes::default(),
    }
}

/// The replica of the tests, with one worker process in each of its two lanes.
fn replica() -> Option<Replica> {
    let mut settings = settings(&["screen", "background"], PATIENCE);
    for (_, lane) in &mut settings.lanes {
        lane.limits.timeout = PATIENCE;
        lane.limits.max_rows = 1 << 21;
        lane.limits.max_result_bytes = ByteSize::new(4 << 30);
        lane.limits.worker_memory = ByteSize::new(1 << 30);
        lane.limits.worker_temp = ByteSize::new(4 << 30);
    }
    settings.defaults = settings.lanes[0].1.limits;
    let clients = Clients {
        jobs: Some(Box::leak(Box::new(jobs()))),
        ..Clients::default()
    };
    let (replica, _) = replica_for("stored-memory", &settings, &PAGES, clients)?;
    Some(replica)
}

/// The question for the text of the first `pages` pages.
fn text_of(pages: u32) -> Value {
    json!({
        "contract": "accipiter.request", "contract_version": "1.0.0",
        "query": {
            "dimensions": ["pages.page_id", "documents.body"],
            "metrics": ["page_count"],
            "filter": format!("pages.page_id < {pages}"),
        },
    })
}

/// The JSON answer of `replica` to `method path`, which has the status `status`.
fn ask(replica: &Replica, token: &str, place: (&str, &str), body: &Value, status: u16) -> Value {
    let body = body.to_string();
    let call = Call::new(place.0, place.1, Some(token));
    let call = if place.0 == "POST" {
        call.with_body(&body)
    } else {
        call
    };
    let answer = replica.send(&call);
    assert_eq!(answer.status, status, "{}", answer.text());
    answer.json()
}

/// How many bytes `GET path` delivers, of which this process keeps none.
fn downloaded(replica: &Replica, token: &str, path: &str) -> u64 {
    let mut stream = TcpStream::connect(replica.address).unwrap();
    stream.set_read_timeout(Some(PATIENCE)).unwrap();
    let head = format!(
        "GET {path} HTTP/1.1\r\nHost: a.test.example\r\nAuthorization: Bearer {token}\r\n\
         Connection: close\r\n\r\n"
    );
    stream.write_all(head.as_bytes()).unwrap();
    let (mut buffer, mut head, mut last) = (vec![0_u8; 1 << 16], Vec::new(), Vec::new());
    let mut bytes = 0;
    while let Ok(more @ 1..) = stream.read(&mut buffer) {
        if bytes == 0 {
            head.extend_from_slice(&buffer[..more]);
        }
        bytes += u64::try_from(more).unwrap();
        last.extend_from_slice(&buffer[..more]);
        last.drain(..last.len().saturating_sub(5));
    }
    let end = head
        .windows(4)
        .position(|four| four == b"\r\n\r\n")
        .unwrap();
    let head = std::str::from_utf8(&head[..end]).unwrap();
    assert!(head.starts_with("HTTP/1.1 200"), "{head}");
    let length = head
        .lines()
        .find_map(|line| line.strip_prefix("content-length: "));
    match length {
        Some(length) => assert_eq!(length.parse(), Ok(bytes - u64::try_from(end).unwrap() - 4)),
        None => assert_eq!(last, b"0\r\n\r\n", "the answer is whole"),
    }
    bytes
}

/// The resident memory of this process, which is the main process of the replica, in bytes.
fn resident() -> u64 {
    let status = std::fs::read_to_string("/proc/self/status").unwrap();
    let line = status.lines().find_map(|line| line.strip_prefix("VmRSS:"));
    let kilobytes = line.unwrap().trim().trim_end_matches(" kB");
    kilobytes.parse::<u64>().unwrap() * 1024
}

/// Runs `work`, and checks that this process took no more than [`MARGIN`] meanwhile.
fn within_the_margin(what: &str, work: impl FnOnce()) {
    let (before, ended) = (resident(), AtomicBool::new(false));
    let most = thread::scope(|scope| {
        let watching = scope.spawn(|| {
            let mut most = 0;
            while !ended.load(Ordering::SeqCst) {
                most = resident().max(most);
                thread::sleep(Duration::from_millis(20));
            }
            most
        });
        // The watching ends also when the work fails.
        let worked = std::panic::catch_unwind(std::panic::AssertUnwindSafe(work));
        ended.store(true, Ordering::SeqCst);
        let most = watching.join().unwrap();
        worked.unwrap_or_else(|failure| std::panic::resume_unwind(failure));
        most
    });
    let grown = most.saturating_sub(before);
    println!("{what}: {} MiB more", grown >> 20);
    assert!(grown < MARGIN, "{what}: {} MiB more", grown >> 20);
}

/// Exports the whole text and downloads the file.
fn export(replica: &Replica, token: &str, format: &str) {
    let body = json!({"request": text_of(EVERY_PAGE), "format": format});
    let job = ask(replica, token, ("POST", "/v1/exports"), &body, 202);
    let status = format!("/v1/exports/{}", job["job_id"].as_str().unwrap());
    let since = Stopwatch::start();
    loop {
        let job = ask(replica, token, ("GET", &status), &Value::Null, 200);
        if job["state"] == "succeeded" {
            break;
        }
        assert!(job["error"].is_null(), "it failed: {job}");
        assert!(since.elapsed() < PATIENCE, "it does not end: {job}");
        thread::sleep(Duration::from_millis(100));
    }
    let bytes = downloaded(replica, token, &format!("{status}/file"));
    if format == "arrow" {
        assert!(bytes > TEXT, "{bytes} bytes");
    }
}

// Covers: behavior/jobs/export.md#6
#[test]
fn job_5_2a_a_result_larger_than_the_margin_keeps_the_memory_stable() {
    let Some(replica) = replica() else {
        return;
    };
    let token = replica.token(
        "reader-1",
        &["accipiter:query", "accipiter:export"],
        "north",
    );
    let set = json!({"request": text_of(8), "page_rows": 4});
    ask(&replica, &token, ("POST", "/v1/pages"), &set, 200);
    for format in ["arrow", "parquet"] {
        within_the_margin(format, || export(&replica, &token, format));
    }
    within_the_margin("pages", || {
        let set = json!({"request": text_of(EVERY_PAGE), "page_rows": 1 << 10});
        let set = ask(&replica, &token, ("POST", "/v1/pages"), &set, 200);
        assert_eq!(set["pages"], 128);
        let job_id = set["job"]["job_id"].as_str().unwrap();
        for number in [1, 64, 128] {
            let bytes = downloaded(&replica, &token, &format!("/v1/pages/{job_id}/{number}"));
            assert!(bytes > 4 << 20, "{bytes} bytes");
        }
    });
    within_the_margin("batch", || {
        let session = ask(&replica, &token, ("POST", "/v1/sessions"), &json!({}), 200);
        let batch = json!({"session": session["ticket"], "requests": [text_of(EVERY_PAGE)]});
        let batch = ask(&replica, &token, ("POST", "/v1/batch"), &batch, 202);
        let request_id = batch["request_ids"][0].as_str().unwrap();
        let bytes = downloaded(
            &replica,
            &token,
            &format!("/v1/requests/{request_id}/result"),
        );
        assert!(bytes > TEXT, "{bytes} bytes");
    });
}
