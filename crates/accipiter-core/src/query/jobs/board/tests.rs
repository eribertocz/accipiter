//! Tests of what a replica knows of the jobs.

use accipiter_contracts::codes::ErrorCode;
use accipiter_contracts::documents::job::JobKind;
use accipiter_ports::{IssuerId, JobRun, ManifestId, Subject, Version};

use super::*;

fn at(seconds: i128) -> UtcTimestamp {
    UtcTimestamp::from_unix_nanoseconds(seconds * 1_000_000_000)
}

fn id(number: u128) -> RequestId {
    RequestId::parse(&uuid(number)).unwrap()
}

fn uuid(number: u128) -> String {
    format!("01890000-0000-7000-8000-{number:012x}")
}

fn owner(user: &str) -> RequestOwner {
    RequestOwner {
        issuer_id: IssuerId::new("issuer".to_owned()).unwrap(),
        subject: Subject::new(user.to_owned()).unwrap(),
    }
}

fn record(number: u128, user: &str, phase: JobPhase) -> JobRecord {
    JobRecord {
        job_id: id(number),
        kind: JobKind::Query,
        owner: owner(user),
        created_at: at(i128::try_from(number).unwrap()),
        manifest_id: ManifestId::new("4bf92f3577b34da6a3ce929d0e0e4736").unwrap(),
        runs: 0,
        interruptions: 0,
        phase,
    }
}

fn queued() -> JobPhase {
    JobPhase::Queued { since: at(0) }
}

fn running(stored_bytes: u64) -> JobPhase {
    JobPhase::Running(JobRun {
        started_at: at(0),
        renewals: 0,
        rows: 0,
        stored_bytes,
    })
}

// Covers: behavior/jobs/background.md#18
#[test]
fn job_2_2a_the_turn_goes_to_the_user_with_the_fewest_running() {
    let mut records: Vec<_> = (1..=20).map(|n| record(n, "busy", queued())).collect();
    records.push(record(21, "other", queued()));
    assert_eq!(next(&records, 4), Some(id(1)));
    records[0].phase = running(0);
    assert_eq!(next(&records, 4), Some(id(21)));
    records[20].phase = running(0);
    // Both run one: the oldest job goes.
    assert_eq!(next(&records, 4), Some(id(2)));
}

#[test]
fn job_2_2a_a_user_runs_no_more_than_its_maximum() {
    let records = [record(1, "busy", running(0)), record(2, "busy", queued())];
    assert_eq!(next(&records, 1), None);
    assert_eq!(next(&records, 2), Some(id(2)));
}

#[test]
fn job_2_4_the_queue_goes_by_age() {
    let records = [
        record(3, "a", queued()),
        record(1, "b", queued()),
        record(2, "b", running(0)),
    ];
    assert_eq!(queue(&records), [id(1), id(3)]);
}

#[test]
fn job_1_4_what_a_job_stores_while_it_runs_counts() {
    let expired = JobPhase::Expired {
        started_at: at(0),
        finished_at: at(0),
        expired_at: at(0),
        read_until: None,
        code: ErrorCode::JobExpired,
    };
    let records = [
        record(1, "a", running(7)),
        record(2, "b", running(5)),
        record(3, "a", expired),
    ];
    let of_a = held(&records, Some(&owner("a")));
    assert_eq!((of_a.running, of_a.stored_bytes), (1, 7));
    assert_eq!(held(&records, None).stored_bytes, 12);
}

#[test]
fn job_2_3a_a_state_is_as_old_as_its_first_reading() {
    let clock = accipiter_ports::TestClock::new(at(0));
    let now = || accipiter_ports::Clock::now_monotonic(&clock);
    let board = Board::default();
    let job = |version: &str| FoundJob {
        record: record(1, "a", running(0)),
        version: Version::new(Some(version.to_owned()), None),
    };
    board.put(job("1"), now());
    clock.advance(Duration::from_secs(40));
    board.put(job("1"), now());
    assert_eq!(board.all(now())[0].1, Duration::from_secs(40));
    board.put(job("2"), now());
    assert_eq!(board.all(now())[0].1, Duration::ZERO);
}
