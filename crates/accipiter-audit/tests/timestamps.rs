//! The time stamps of the seals from outside, with in-memory places, the clock of the ports and
//! a time-stamp service of the tests whose responses are signed with RSA and with ECDSA
//! (AUD-7.5, AUD-7.7, AUD-7.8; test cases 13 to 18 of `chain-and-seals.md`).

#![cfg(test)]

mod common;

use std::sync::Arc;
use std::time::Duration;

use accipiter_audit::{FollowRound, SealFollower, SealRound, TimestampAuthority};
use accipiter_ports::{AuditReader, ObjectKey, SeededRandomness, TimestampEntry, Verification};
use aws_lc_rs::digest::{SHA256, digest};
use common::reading::{publish_key, reader, test_day};
use common::seals::{Places, Replica, action};
use common::tsa::{Behavior, Signer, TestTsa, read_request, stamps};
use common::{Shared, Time, block_on};

type Follower = SealFollower<Shared, Time, Time, Shared, Shared>;

/// A replica, its two services, RSA `tsa-a` and ECDSA `tsa-b`, and the follower of its seals.
struct Bench {
    places: Places,
    replica: Replica,
    tsa_a: Arc<TestTsa>,
    tsa_b: Arc<TestTsa>,
    follower: Follower,
}

fn bench() -> Bench {
    let places = Places::new();
    let time = Time(Arc::clone(&places.time));
    let tsa_a = TestTsa::new(Signer::rsa(), time.clone());
    let tsa_b = TestTsa::new(Signer::ecdsa(), time);
    let replica = block_on(places.replica(7));
    let authorities: Vec<TimestampAuthority> =
        vec![tsa_a.authority("tsa-a"), tsa_b.authority("tsa-b")];
    let follower = replica.log.seal_follower(
        places.seals_store(),
        None::<Shared>,
        authorities,
        Arc::new(SeededRandomness::new(11)),
    );
    Bench {
        places,
        replica,
        tsa_a,
        tsa_b,
        follower,
    }
}

impl Bench {
    /// One interval: the clock moves 60 seconds, a seal is stored and followed.
    fn seal_and_follow(&self) -> FollowRound {
        self.places.advance(Duration::from_secs(60));
        block_on(async {
            assert!(matches!(
                self.replica.sealer.tick().await,
                Ok(SealRound::Stored(_))
            ));
            self.follower.round().await
        })
    }

    fn stamps(&self) -> Vec<String> {
        stamps(&self.places.seals)
    }

    fn alarm_records(&self) -> Vec<(String, String)> {
        self.places
            .chain(&self.replica.chain_id())
            .iter()
            .filter(|record| action(record) == Some("alarm"))
            .map(|record| {
                (
                    record["asked"]["target"].as_str().unwrap().to_owned(),
                    record["outcome"]["alarm"].as_str().unwrap().to_owned(),
                )
            })
            .collect()
    }

    fn verify(&self) -> Verification {
        block_on(async {
            publish_key(&self.places).await;
            let services = vec![self.tsa_a.declared("tsa-a"), self.tsa_b.declared("tsa-b")];
            let (reading, _) = reader(&self.places);
            let reading = reading.with_sources(
                None::<Shared>,
                Arc::new(Time(Arc::clone(&self.places.time))),
                Duration::from_secs(60),
                services,
            );
            reading.verify(&test_day()).await.unwrap()
        })
    }
}

fn entry(seal_seq: u64, service: &str) -> TimestampEntry {
    TimestampEntry {
        seal_seq,
        service: service.to_owned(),
    }
}

#[test]
fn aud_7_5_aud_7_7_test_case_13_two_services_stamp_each_seal_and_each_verifies() {
    let bench = bench();
    let round = bench.seal_and_follow();
    assert!(round.timestamps_complete);
    assert_eq!(
        bench.stamps(),
        [
            "seals/00000000000000000001.tsa-a.tsr",
            "seals/00000000000000000001.tsa-b.tsr"
        ]
    );
    let verification = bench.verify();
    assert_eq!(verification.discrepancy, None);
    assert_eq!(verification.timestamps.invalid, []);
    assert_eq!(verification.timestamps.missing, []);
    assert_eq!(block_on(bench.follower.alarms_open()), (false, false));
    assert_eq!(bench.alarm_records(), []);
}

#[test]
fn aud_7_7_aud_7_8_test_case_14_another_nonce_is_refused_raises_the_alarm_and_is_asked_again() {
    let bench = bench();
    bench.tsa_a.set(Behavior::OtherNonce);
    let round = bench.seal_and_follow();
    assert!(!round.timestamps_complete);
    assert_eq!(bench.stamps(), ["seals/00000000000000000001.tsa-b.tsr"]);
    assert_eq!(block_on(bench.follower.alarms_open()), (false, true));
    assert_eq!(
        bench.alarm_records(),
        [("seal_timestamp_failed".to_owned(), "open".to_owned())]
    );
    bench.tsa_a.set(Behavior::Grant);
    assert!(bench.seal_and_follow().timestamps_complete);
    assert_eq!(
        bench.stamps(),
        [
            "seals/00000000000000000001.tsa-a.tsr",
            "seals/00000000000000000001.tsa-b.tsr",
            "seals/00000000000000000002.tsa-a.tsr",
            "seals/00000000000000000002.tsa-b.tsr"
        ]
    );
    assert_eq!(block_on(bench.follower.alarms_open()), (false, false));
    assert_eq!(
        bench.alarm_records(),
        [
            ("seal_timestamp_failed".to_owned(), "open".to_owned()),
            ("seal_timestamp_failed".to_owned(), "closed".to_owned())
        ]
    );
}

#[test]
fn aud_7_7_test_case_15_a_response_signed_by_another_certificate_is_refused() {
    let bench = bench();
    bench.tsa_b.set(Behavior::OtherSigner);
    assert!(!bench.seal_and_follow().timestamps_complete);
    assert_eq!(bench.stamps(), ["seals/00000000000000000001.tsa-a.tsr"]);
    assert_eq!(block_on(bench.follower.alarms_open()), (false, true));
}

#[test]
fn aud_7_7_a_refused_status_and_a_late_clock_are_refused() {
    let bench = bench();
    bench.tsa_a.set(Behavior::Refuse);
    bench.tsa_b.set(Behavior::Late);
    assert!(!bench.seal_and_follow().timestamps_complete);
    assert_eq!(bench.stamps(), Vec::<String>::new());
}

#[test]
fn aud_7_8_test_case_16_both_services_down_for_one_hour() {
    let bench = bench();
    bench.tsa_a.set(Behavior::Down);
    bench.tsa_b.set(Behavior::Down);
    for _ in 0..60 {
        assert!(!bench.seal_and_follow().timestamps_complete);
        assert!(bench.replica.log.is_ready(), "serving continues");
    }
    assert_eq!(bench.stamps(), Vec::<String>::new());
    assert_eq!(
        bench.alarm_records(),
        [("seal_timestamp_failed".to_owned(), "open".to_owned())]
    );
    bench.tsa_a.set(Behavior::Grant);
    bench.tsa_b.set(Behavior::Grant);
    assert!(bench.seal_and_follow().timestamps_complete);
    assert_eq!(bench.stamps().len(), 61 * 2, "every seal of that hour");
    assert_eq!(bench.verify().timestamps.missing, []);
}

#[test]
fn aud_7_8_a_seal_older_than_24_hours_is_not_asked_again() {
    let bench = bench();
    bench.tsa_a.set(Behavior::Down);
    bench.seal_and_follow();
    bench.places.advance(Duration::from_secs(24 * 60 * 60));
    bench.tsa_a.set(Behavior::Grant);
    assert!(bench.seal_and_follow().timestamps_complete);
    assert_eq!(
        bench.stamps(),
        [
            "seals/00000000000000000001.tsa-b.tsr",
            "seals/00000000000000000002.tsa-a.tsr",
            "seals/00000000000000000002.tsa-b.tsr"
        ]
    );
}

#[test]
fn aud_7_8_test_case_17_a_changed_time_stamp_is_reported_without_changing_the_answer() {
    let bench = bench();
    bench.seal_and_follow();
    bench.seal_and_follow();
    let key = ObjectKey::new("seals/00000000000000000002.tsa-a.tsr").unwrap();
    {
        let mut objects = bench.places.seals.objects.lock().unwrap();
        let bytes = objects.get_mut(&key).unwrap();
        let last = bytes.len() - 1;
        bytes[last] ^= 0x01;
    }
    let removed = ObjectKey::new("seals/00000000000000000001.tsa-b.tsr").unwrap();
    bench.places.seals.objects.lock().unwrap().remove(&removed);
    let verification = bench.verify();
    assert_eq!(verification.discrepancy, None);
    assert_eq!(verification.timestamps.invalid, [entry(2, "tsa-a")]);
    assert_eq!(verification.timestamps.missing, [entry(1, "tsa-b")]);
}

#[test]
fn aud_7_5_test_case_18_the_request_holds_only_the_hash_of_the_seal_and_a_nonce() {
    let bench = bench();
    bench.seal_and_follow();
    let seal = bench.places.seals()[0].1.clone();
    let requests = bench.tsa_a.requests.lock().unwrap().clone();
    assert_eq!(requests.len(), 1);
    let request = read_request(&requests[0]);
    assert_eq!(request.version, 1);
    assert!(request.cert_req);
    assert_eq!(request.req_policy, None);
    assert_eq!(
        request.message_imprint.hashed_message.as_bytes(),
        digest(&SHA256, &seal).as_ref()
    );
    assert_eq!(
        request.message_imprint.hash_algorithm.oid.to_string(),
        "2.16.840.1.101.3.4.2.1"
    );
    let nonce = request.nonce.clone().unwrap();
    assert!(nonce.as_bytes().len() <= 8);
    let other = read_request(&bench.tsa_b.requests.lock().unwrap()[0]);
    assert_ne!(other.nonce.unwrap(), nonce, "each request draws its nonce");
    assert_eq!(
        der::Encode::to_der(&request).unwrap(),
        requests[0],
        "nothing else is sent"
    );
}
