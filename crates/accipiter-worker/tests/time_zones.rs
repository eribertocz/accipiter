//! SES-3.3 and EXD-2.5 through a real worker process of this binary: the time-zone names of the
//! engine, read with one fixed request.

#![cfg(test)]

mod common;

use std::fs;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use accipiter_executor_duckdb::{
    Clock, ExecutorStartFailure, TimeZoneReadFailure, TimeZoneReading, read_time_zone_names,
    read_time_zone_names_expecting,
};
use common::{Directories, HandClock, resources, root};

fn reading(test: &str) -> TimeZoneReading {
    TimeZoneReading {
        program: PathBuf::from(env!("CARGO_BIN_EXE_accipiter-worker")),
        resources: resources(),
        temporary_root: root(test).join("temporary"),
        timeout: Duration::from_secs(60),
    }
}

fn clock() -> Arc<dyn Clock> {
    Arc::new(HandClock::default())
}

#[test]
fn ses_3_3_the_names_are_read_from_a_worker_process_and_compared_byte_for_byte() {
    let names = read_time_zone_names(&reading("names"), &Directories, &clock()).unwrap();
    assert!(names.contains("America/La_Paz"));
    assert!(names.contains("UTC"));
    assert!(!names.contains("america/la_paz"));
    assert!(!names.contains("Mars/Olympus"));
}

#[test]
fn ses_3_3_the_worker_process_leaves_no_extension_directory() {
    let reading = reading("leaves-nothing");
    read_time_zone_names(&reading, &Directories, &clock()).unwrap();
    let extensions = reading.temporary_root.join("extensions");
    assert_eq!(fs::read_dir(&extensions).unwrap().count(), 0);
    let temporary = reading.temporary_root.join("time-zones");
    assert_eq!(fs::read_dir(&temporary).unwrap().count(), 0);
}

#[test]
fn ses_3_3_a_worker_binary_that_cannot_be_launched_is_a_failure() {
    let mut reading = reading("no-binary");
    reading.program = reading.temporary_root.join("absent");
    let failure = read_time_zone_names(&reading, &Directories, &clock()).unwrap_err();
    assert_eq!(
        failure,
        TimeZoneReadFailure::Start(ExecutorStartFailure::Launch)
    );
}

#[test]
fn exd_2_5_the_names_are_those_of_the_checked_engine_build() {
    let failure =
        read_time_zone_names_expecting(&reading("version"), &Directories, &clock(), "v0.0.1")
            .unwrap_err();
    assert_eq!(
        failure,
        TimeZoneReadFailure::Start(ExecutorStartFailure::EngineVersion)
    );
}

#[test]
fn exd_2_5_the_names_come_from_the_icu_data_of_the_build() {
    let names = read_time_zone_names(&reading("icu"), &Directories, &clock()).unwrap();
    for name in [
        "Europe/Madrid",
        "Asia/Tokyo",
        "Etc/GMT+4",
        "America/New_York",
    ] {
        assert!(names.contains(name), "{name}");
    }
    assert!(names.len() > 400, "{}", names.len());
}
