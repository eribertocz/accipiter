//! A session closed on one replica and used on another, against a real S3-compatible server,
//! not an in-memory fake (TST-3.6): the test case 11 of `spec/behavior/session/tickets.md` and
//! the case 7 of `spec/architecture/storage.md` (SES-7.2, OPS-3.3), with the key history in the
//! durable place (SES-2.9) and the closed sessions in the work place, deleted once expired
//! (OPS-2.5).
//!
//! The test needs the server running, so it is ignored by `cargo test` and run by
//! `just object-storage`, which the `object-storage` job of CI calls after it starts the server
//! and creates the buckets `accipiter-durable` and `accipiter-work`. The server is reached at
//! `ACCIPITER_TEST_S3_ENDPOINT`, with the credentials `ACCIPITER_TEST_S3_ACCESS_KEY_ID` and
//! `ACCIPITER_TEST_S3_SECRET_ACCESS_KEY`. Each run opens sessions with new identifiers, so runs
//! do not share a closed session. The key and the owner are invented (TST-3.5).

#![cfg(test)]

use std::fs;
use std::future::Future;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use accipiter_contracts::Timestamp;
use accipiter_contracts::codes::TicketCause;
use accipiter_ports::{
    Clock, IssuerId, ObjectKey, ObjectStore, Subject, SystemClock, SystemRandomness, TestClock,
    UtcTimestamp, generate_request_id,
};
use accipiter_session::{
    SessionDescription, SessionKind, SessionTickets, TicketKey, TicketRejection, TicketSettings,
};
use accipiter_storage::places::{
    BucketName, LocalDeclaration, MaxBytes, Place, PlaceDeclaration, PlaceLocation, Places,
    S3Endpoint, StorageDeclaration, Transport, WorkPlace,
};
use accipiter_storage::secrets::{SecretReader, SecretReference};

/// The bucket the `object-storage` job creates for the durable place.
const DURABLE_BUCKET: &str = "accipiter-durable";

/// The bucket the `object-storage` job creates for the work place.
const WORK_BUCKET: &str = "accipiter-work";

/// Eight hours, the default duration of a session.
const EIGHT_HOURS: i64 = 28_800;

fn block_on<F: Future>(future: F) -> F::Output {
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap()
        .block_on(future)
}

fn variable(name: &str) -> String {
    std::env::var(name).unwrap_or_else(|_| panic!("{name} is not set"))
}

#[cfg(unix)]
fn restrict(path: &Path, mode: u32) {
    use std::os::unix::fs::PermissionsExt;
    fs::set_permissions(path, fs::Permissions::from_mode(mode)).unwrap();
}

#[cfg(not(unix))]
fn restrict(_path: &Path, _mode: u32) {}

fn new_directory(root: &Path, name: &str) -> PathBuf {
    let path = root.join(name);
    fs::create_dir_all(&path).unwrap();
    restrict(&path, 0o700);
    path
}

/// A secrets directory under `root` with the credentials of the server in `storage`.
fn secrets(root: &Path) -> SecretReader {
    let secrets = new_directory(root, "secrets");
    let credentials = secrets.join("storage");
    fs::write(
        &credentials,
        format!(
            "{}\n{}\n",
            variable("ACCIPITER_TEST_S3_ACCESS_KEY_ID"),
            variable("ACCIPITER_TEST_S3_SECRET_ACCESS_KEY")
        ),
    )
    .unwrap();
    restrict(&credentials, 0o600);
    SecretReader::open(secrets).unwrap()
}

/// The places of one replica: the durable and work places in the real buckets, the others
/// local.
fn open_replica(name: &str) -> Places {
    let unique = generate_request_id(&SystemClock::new(), &SystemRandomness::new()).unwrap();
    let root = std::env::temp_dir().join(format!("accipiter-closed-sessions-{unique}-{name}"));
    let secrets = secrets(&root);
    let max_bytes = MaxBytes::new(1 << 24).unwrap();
    let bucket = |name: &str| PlaceDeclaration {
        location: PlaceLocation::S3 {
            bucket: BucketName::new(name).unwrap(),
            credentials: SecretReference::named("storage").unwrap(),
        },
        max_bytes,
    };
    let declaration = StorageDeclaration {
        s3: Some(
            S3Endpoint::new(
                &variable("ACCIPITER_TEST_S3_ENDPOINT"),
                "us-east-1",
                true,
                Transport::DevelopmentAllowsHttp,
            )
            .unwrap(),
        ),
        durable: bucket(DURABLE_BUCKET),
        durable_expiry: None,
        seals: PlaceDeclaration {
            location: PlaceLocation::Local {
                path: new_directory(&root, "seals"),
            },
            max_bytes,
        },
        work: bucket(WORK_BUCKET),
        local_temporary: LocalDeclaration {
            path: new_directory(&root, "local_temp"),
            max_bytes,
        },
        seals_copy: None,
    };
    block_on(Places::open(
        &declaration,
        &secrets,
        Arc::new(SystemClock::new()),
    ))
    .unwrap()
}

/// The PKCS#8 v1 DER document of the Ed25519 key whose seed is 32 bytes of `seed` (RFC 8410).
fn pkcs8(seed: u8) -> Vec<u8> {
    let mut document = vec![
        0x30, 0x2e, 0x02, 0x01, 0x00, 0x30, 0x05, 0x06, 0x03, 0x2b, 0x65, 0x70, 0x04, 0x22, 0x04,
        0x20,
    ];
    document.extend([seed; 32]);
    document
}

fn settings() -> TicketSettings {
    TicketSettings {
        resource: "https://accipiter.company.example".to_owned(),
        environment: "prod".to_owned(),
        max_duration_seconds: 86_400,
        closed_sessions_poll: Duration::from_secs(5),
    }
}

/// The tickets of a replica over `places`, which signs with the invented key of seed 7.
fn replica<'places>(
    places: &'places Places,
    clock: &Arc<TestClock>,
) -> SessionTickets<&'places Place, &'places WorkPlace> {
    let clock: Arc<dyn Clock> = clock.clone();
    block_on(SessionTickets::start(
        TicketKey::from_pkcs8(&pkcs8(7)).unwrap(),
        settings(),
        places.durable(),
        places.work(),
        clock,
        Arc::new(SystemRandomness::new()),
    ))
    .unwrap()
}

/// A current session of `owner`, issued at `issued_at` for eight hours.
fn description(owner: &(IssuerId, Subject), issued_at: i64) -> SessionDescription {
    SessionDescription {
        issuer_id: owner.0.clone(),
        subject: owner.1.clone(),
        model: "mh-4f2a".to_owned(),
        manifest: "m-2026-11-28-01".to_owned(),
        reference_time: Timestamp::try_from("2026-11-28T08:00:00.000000-04:00".to_owned()).unwrap(),
        time_zone: "America/La_Paz".to_owned(),
        kind: SessionKind::Current,
        issued_at,
        expires_at: issued_at + EIGHT_HOURS,
        expiry_shortened: false,
    }
}

#[test]
#[ignore = "needs the S3-compatible server of `just object-storage`"]
fn ses_7_2_ops_3_3_a_session_closed_on_one_replica_is_rejected_on_the_other_after_its_poll() {
    let (first_places, second_places) = (open_replica("first"), open_replica("second"));
    let now = SystemClock::new().now_utc().unix_nanoseconds();
    let start = now - now.rem_euclid(1_000_000_000);
    let clock = Arc::new(TestClock::new(UtcTimestamp::from_unix_nanoseconds(start)));
    let first = replica(&first_places, &clock);
    let second = replica(&second_places, &clock);
    let issued_at = i64::try_from(start / 1_000_000_000).unwrap();
    let owner = (
        IssuerId::new("corporate".to_owned()).unwrap(),
        Subject::new("u-1842".to_owned()).unwrap(),
    );
    let ticket = block_on(first.issue(&description(&owner, issued_at)))
        .unwrap()
        .ticket;
    let validate =
        |replica: &SessionTickets<_, _>| block_on(replica.validate(&ticket, &owner.0, &owner.1));
    let claims = validate(&second).unwrap();
    block_on(first.close(&claims)).unwrap();
    let closed = Err(TicketRejection::Invalid(TicketCause::Closed));
    assert_eq!(validate(&first).map(|_| ()), closed);
    assert!(validate(&second).is_ok());
    clock.advance(Duration::from_secs(5));
    assert!(block_on(second.poll_if_due()));
    assert_eq!(validate(&second).map(|_| ()), closed);
    let object = ObjectKey::new(&format!(
        "closed-sessions/{}.json",
        claims.session_id.as_str()
    ))
    .unwrap();
    let places = open_replica("reader");
    assert!(
        block_on(ObjectStore::read(places.work(), &object))
            .unwrap()
            .is_some()
    );
    clock.advance(Duration::from_secs(u64::try_from(EIGHT_HOURS).unwrap()));
    assert!(block_on(second.poll_if_due()));
    assert_eq!(
        block_on(ObjectStore::read(places.work(), &object)).unwrap(),
        None
    );
}
