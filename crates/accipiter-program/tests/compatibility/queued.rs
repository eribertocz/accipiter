//! What the coexistence test does with a request that waits in a queue of the branch (test case 6
//! of `operations.md`): it stops the only worker process, so that one request holds it and the
//! next one waits for as long as the test needs, and reads what the durable place holds of it.

use std::path::Path;
use std::process::{Command, Stdio};
use std::time::Duration;

use accipiter_storage::s3::S3Bucket;
use serde_json::{Value, json};

use super::block_on;
use super::http::{Answer, QUESTION, send, token};
use super::inputs::Inputs;
use super::replica::Replica;
use super::run::Run;
use super::stores::{self, DURABLE_BUCKET, SEALS_BUCKET};

/// What only the branch knows: its requests wait longer than this test lasts.
pub const PATIENT_LANE: &str =
    "\n[limits.lanes.screen]\ntimeout_seconds = 300\nqueue_wait_seconds = 300\n";

/// How many times, a fifth of a second apart, something is looked for before it counts as not
/// happening.
const ATTEMPTS: u32 = 300;

/// Asks `replica` the question of the test with the column `name`, so that no other request shares
/// its execution.
pub fn ask(replica: &Replica, name: &str) -> Answer {
    let mut question: Value = serde_json::from_str(QUESTION).unwrap();
    question["query"]["metrics"][0]["alias"] = json!(name);
    let (user, body) = (user(replica), question.to_string());
    let path = "/v1/query";
    send(replica.address, "POST", path, Some(&user), Some(&body))
}

fn user(replica: &Replica) -> String {
    token(replica.address, &["accipiter:query"])
}

/// The worker processes of a replica, stopped until it is dropped.
pub struct StoppedWorkers(u32);

impl StoppedWorkers {
    /// Stops those of `replica`.
    pub fn of(replica: &Replica) -> Self {
        let stopped = Self(replica.process());
        assert!(stopped.signal("STOP"), "{} has one", replica.name);
        stopped
    }

    fn signal(&self, signal: &str) -> bool {
        let of_the_replica = [&format!("-{signal}"), "-P", &self.0.to_string()];
        let status = Command::new("pkill").args(of_the_replica).status();
        status.is_ok_and(|status| status.success())
    }
}

impl Drop for StoppedWorkers {
    fn drop(&mut self) {
        self.signal("CONT");
    }
}

/// What `find` finds, asked until it does.
pub fn until<T>(what: &str, find: impl Fn() -> Option<T>) -> T {
    for _ in 0..ATTEMPTS {
        if let Some(found) = find() {
            return found;
        }
        std::thread::sleep(Duration::from_millis(200));
    }
    panic!("{what}");
}

/// The identifiers of the requests with a status in `durable`.
pub fn requests(durable: &S3Bucket) -> Vec<String> {
    let listed = block_on(durable.list("requests/")).unwrap();
    let identifier = |key: &str| Some(key.split('/').nth(1)?.to_owned());
    listed.iter().filter_map(|it| identifier(&it.key)).collect()
}

/// The request that is not one of `earlier` and that `durable` holds as `running`, with the
/// position of one that `waits`, or without it.
pub fn stored_one(durable: &S3Bucket, earlier: &[String], waits: bool) -> Option<String> {
    let is_one = |id: &String| {
        let status = stored_status(durable, id);
        status
            .is_some_and(|it| it["status"] == "running" && waits != it["queue_position"].is_null())
    };
    let mut requests = requests(durable).into_iter();
    requests.find(|id| !earlier.contains(id) && is_one(id))
}

/// The last status that `durable` holds of the request `id`.
fn stored_status(durable: &S3Bucket, id: &str) -> Option<Value> {
    let listed = block_on(durable.list(&format!("requests/{id}/status/"))).unwrap();
    let last = listed.iter().map(|object| &object.key).max()?;
    let bytes = block_on(durable.get(last)).unwrap()?.bytes;
    Some(serde_json::from_slice(&bytes).unwrap())
}

/// Cancels the request `id` through `replica`.
pub fn cancel(replica: &Replica, id: &str) {
    let answer = ask_of(replica, "DELETE", id);
    let status = answer.status;
    assert!((200..300).contains(&status), "{status}: {}", answer.text());
}

/// `method` on the request `id` through `replica`, by the user of the test.
fn ask_of(replica: &Replica, method: &str, id: &str) -> Answer {
    let path = format!("/v1/requests/{id}");
    send(replica.address, method, &path, Some(&user(replica)), None)
}

/// The `status` of the request `id`, as `replica` answers it.
pub fn status_of(replica: &Replica, id: &str) -> String {
    let answer = ask_of(replica, "GET", id);
    assert_eq!(answer.status, 200, "{}: {}", replica.name, answer.text());
    answer.json()["status"].as_str().unwrap().to_owned()
}

/// What `backup verify` of the previous version answers over a copy of the durable and seals
/// places of `run`, whose replicas are stopped. The buckets also hold what the other tests of the
/// server sealed, so it is given every public key of `seal-keys/` (AUD-8.3b).
pub fn previous_backup_verify(run: &Run, inputs: &Inputs) -> String {
    let secrets = run.client_secrets();
    let copy = run.root.join("copy");
    copy_bucket(
        &stores::bucket(&secrets, DURABLE_BUCKET),
        &copy.join("durable"),
    );
    copy_bucket(
        &stores::seals_bucket(&secrets, SEALS_BUCKET),
        &copy.join("seals"),
    );
    let keys = run.root.join("keys.json");
    std::fs::write(&keys, json!({"keys": published_keys(&copy)}).to_string()).unwrap();
    let output = Command::new(inputs.previous_program())
        .args(["backup", "verify", "--config", "accipiter.toml"])
        .args(["--source".as_ref(), copy.as_os_str()])
        .args(["--keys".as_ref(), keys.as_os_str()])
        .current_dir(run.root.join("previous"))
        .env_clear()
        .stdin(Stdio::null())
        .output()
        .unwrap();
    String::from_utf8_lossy(&output.stdout).into_owned()
}

/// The public seal keys of the copy `copy`.
fn published_keys(copy: &Path) -> Vec<Value> {
    let listed = std::fs::read_dir(copy.join("seals/seal-keys")).unwrap();
    listed
        .map(|entry| {
            let key = std::fs::read(entry.unwrap().path()).unwrap();
            serde_json::from_slice(&key).unwrap()
        })
        .collect()
}

/// Copies every object of `bucket` to the directory `target`.
fn copy_bucket(bucket: &S3Bucket, target: &Path) {
    for object in block_on(bucket.list("")).unwrap() {
        let Some(stored) = block_on(bucket.get(&object.key)).unwrap() else {
            continue;
        };
        let file = target.join(&object.key);
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        std::fs::write(file, stored.bytes).unwrap();
    }
}
