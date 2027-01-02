use std::collections::BTreeMap;

use accipiter_contracts::codes::ErrorCode;
use accipiter_contracts::common::Door;
use accipiter_contracts::documents::request::{Request, RequestForm};
use accipiter_contracts::failure::AccipiterError;
use accipiter_ports::{
    Identity, IssuerId, JobPhase, JobPin, JobPlace, JobRun, JobWork, Lane, ManifestId,
    ModelVersion, RequestOwner, Scope, SeededRandomness, Segment, StoredResult, Subject, UserType,
};
use serde_json::json;

use super::*;
use crate::test_store::{Memory, block_on};

fn id(last: char) -> RequestId {
    RequestId::parse(&format!("01890a5d-ac96-774b-bcce-b302099a805{last}")).unwrap()
}

fn at(seconds: i128) -> UtcTimestamp {
    UtcTimestamp::from_unix_nanoseconds(seconds * 1_000_000_000)
}

fn owner() -> RequestOwner {
    RequestOwner {
        issuer_id: IssuerId::new("company".to_owned()).unwrap(),
        subject: Subject::new("analyst-1".to_owned()).unwrap(),
    }
}

fn manifest() -> ManifestId {
    ManifestId::new(&"a".repeat(32)).unwrap()
}

fn record(job_id: RequestId, phase: JobPhase) -> JobRecord {
    JobRecord {
        job_id,
        work: JobWork::Query,
        owner: owner(),
        created_at: at(1),
        manifest_id: Some(manifest()),
        runs: 2,
        interruptions: 1,
        phase,
    }
}

fn request() -> JobRequest {
    let query = json!({ "metrics": ["REVENUE"], "filters": ["secret-value"] });
    let form = RequestForm::Query(query.as_object().unwrap().clone());
    JobRequest {
        identity: Identity {
            issuer_id: owner().issuer_id,
            subject: owner().subject,
            user_type: UserType::External,
            lane: Lane::new("screen".to_owned()),
            scopes: [Scope::Query, Scope::Background].into(),
            roles: ["SALES".to_owned()].into(),
            attributes: BTreeMap::from([("REGION".to_owned(), json!(["north", 3]))]),
            actor: Some("agent".to_owned()),
            token_id: None,
            expires_at: at(9),
        },
        door: Door::Api,
        request: Request::asking(form),
        pin: JobPin {
            session_id: None,
            past_session: false,
            model: ModelVersion::new(&"b".repeat(64)).unwrap(),
            manifest_id: manifest(),
            reference_time: "2026-09-01T00:00:00Z".to_owned(),
            time_zone: "UTC".to_owned(),
        },
    }
}

fn phases() -> Vec<JobPhase> {
    let error = AccipiterError::new(ErrorCode::JobInterrupted, id('1'));
    let stopped = |started_at, cancelled| JobPhase::Stopped {
        started_at,
        finished_at: at(3),
        cancelled,
        error: Box::new(error.clone().document().unwrap()),
    };
    vec![
        JobPhase::Queued { since: at(2) },
        JobPhase::Running(JobRun {
            place: JobPlace::Caller,
            started_at: at(2),
            renewals: 3,
            rows: 4,
            stored_bytes: 5,
        }),
        JobPhase::Succeeded {
            started_at: at(2),
            finished_at: at(3),
            result: StoredResult {
                run: 2,
                parts: 1,
                stored_bytes: 10,
                rows: 2,
                bytes: 8,
                fingerprint: "f".to_owned(),
                computed_at: at(3),
                plan_hash: "p".to_owned(),
                cache_key: "k".to_owned(),
                engine_version: "1.0.0".to_owned(),
                expires_at: at(4),
                segments: vec![Segment { parts: 1, rows: 2 }],
            },
            read_until: Some(at(5)),
        },
        stopped(None, true),
        stopped(Some(at(2)), false),
        JobPhase::Expired {
            started_at: at(2),
            finished_at: at(3),
            expired_at: at(4),
            read_until: None,
            code: ErrorCode::JobExpired,
        },
    ]
}

fn jobs(store: &Memory, key: u8) -> WorkJobStore<&Memory> {
    let randomness = Arc::new(SeededRandomness::new(u64::from(key)));
    WorkJobStore::new(store, JobKey::new(&[key; 32]).unwrap(), randomness)
}

#[test]
fn job_1_4a_every_state_and_the_request_are_read_back_as_they_were_written() {
    for phase in phases() {
        let store = Memory::default();
        let (jobs, record) = (jobs(&store, 1), record(id('1'), phase));
        let version = block_on(jobs.create(&record, Some(&request()))).unwrap();
        let found = block_on(jobs.find(id('1'))).unwrap().unwrap();
        assert_eq!(found, FoundJob { record, version });
        assert_eq!(block_on(jobs.request(id('1'))), Ok(Some(request())));
        assert_eq!(block_on(jobs.list()), Ok(vec![id('1')]));
    }
}

#[test]
fn job_2_2a_a_state_is_written_only_over_the_one_that_was_read() {
    let store = Memory::default();
    let jobs = jobs(&store, 1);
    let queued = record(id('1'), phases().remove(0));
    let running = record(id('1'), phases().remove(1));
    let version = block_on(jobs.create(&queued, Some(&request()))).unwrap();
    let next = block_on(jobs.update(&running, &version)).unwrap();
    assert!(next.is_some());
    assert_eq!(block_on(jobs.update(&queued, &version)), Ok(None));
    let found = block_on(jobs.find(id('1'))).unwrap().unwrap();
    assert_eq!(found.record, running);
}

// Covers: behavior/jobs/background.md#21
#[test]
fn job_1_4a_job_3_6_a_part_is_read_only_in_its_place() {
    let store = Memory::default();
    let jobs = jobs(&store, 1);
    block_on(jobs.write_part(id('1'), 1, 0, b"first".to_vec())).unwrap();
    block_on(jobs.write_part(id('1'), 1, 1, b"second".to_vec())).unwrap();
    assert_eq!(
        block_on(jobs.read_part(id('1'), 1, 1)),
        Ok(Some(b"second".to_vec()))
    );
    assert_eq!(block_on(jobs.read_part(id('1'), 2, 1)), Ok(None));
    {
        let mut objects = store.0.lock().unwrap();
        let names: Vec<ObjectKey> = objects.keys().cloned().collect();
        let first = objects[&names[0]].bytes.clone();
        let second = objects[&names[1]].bytes.clone();
        objects.get_mut(&names[0]).unwrap().bytes = second;
        objects.get_mut(&names[1]).unwrap().bytes = first;
    }
    assert_eq!(block_on(jobs.read_part(id('1'), 1, 0)), Ok(None));
    assert_eq!(block_on(jobs.read_part(id('1'), 1, 1)), Ok(None));
}

#[test]
fn job_1_4a_what_another_key_sealed_is_absent_and_goes_when_its_time_comes() {
    let store = Memory::default();
    store.at(at(10));
    let (old, new) = (jobs(&store, 1), jobs(&store, 2));
    block_on(old.create(&record(id('1'), phases().remove(0)), Some(&request()))).unwrap();
    block_on(old.write_part(id('1'), 1, 0, b"part".to_vec())).unwrap();
    block_on(new.create(&record(id('2'), phases().remove(0)), Some(&request()))).unwrap();
    assert_eq!(block_on(new.find(id('1'))), Ok(None));
    assert_eq!(block_on(new.request(id('1'))), Ok(None));
    let known = BTreeSet::from([id('2')]);
    block_on(new.remove_strays(&known, at(10))).unwrap();
    assert_eq!(store.0.lock().unwrap().len(), 5);
    block_on(new.remove_strays(&known, at(11))).unwrap();
    assert_eq!(store.0.lock().unwrap().len(), 2);
    assert_eq!(block_on(new.list()), Ok(vec![id('2')]));
}

#[test]
fn job_3_4_a_result_is_removed_alone_and_a_job_with_everything() {
    let store = Memory::default();
    let jobs = jobs(&store, 1);
    block_on(jobs.create(&record(id('1'), phases().remove(0)), Some(&request()))).unwrap();
    for run in 1..=2 {
        block_on(jobs.write_part(id('1'), run, 0, b"part".to_vec())).unwrap();
    }
    block_on(jobs.write_part(id('2'), 1, 0, b"part".to_vec())).unwrap();
    block_on(jobs.remove_result(id('1'), 1)).unwrap();
    let part = |run| block_on(jobs.read_part(id('1'), run, 0)).unwrap();
    assert_eq!((part(1), part(2)), (None, Some(b"part".to_vec())));
    block_on(jobs.remove_result(id('1'), 2)).unwrap();
    assert_eq!(store.0.lock().unwrap().len(), 3);
    block_on(jobs.remove(id('1'))).unwrap();
    assert_eq!(store.0.lock().unwrap().len(), 1);
}

// Covers: behavior/jobs/background.md#23
#[test]
fn job_1_4a_nothing_in_the_work_place_tells_an_identity_a_question_or_a_value() {
    let store = Memory::default();
    let jobs = jobs(&store, 1);
    for (number, phase) in phases().into_iter().enumerate() {
        let job_id = id(char::from_digit(u32::try_from(number).unwrap(), 10).unwrap());
        block_on(jobs.create(&record(job_id, phase), Some(&request()))).unwrap();
        block_on(jobs.write_part(job_id, 1, 0, b"result-value".to_vec())).unwrap();
    }
    for (name, kept) in store.0.lock().unwrap().iter() {
        let text = format!("{name}{}", String::from_utf8_lossy(&kept.bytes));
        for word in [
            "analyst-1",
            "company",
            "REVENUE",
            "secret-value",
            "north",
            "result-value",
        ] {
            assert!(!text.contains(word), "{name}");
        }
    }
}
