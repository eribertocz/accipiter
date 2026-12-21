//! The waits of these tests on real time (CIN-3.3): a slow runner never fails a test before the
//! time limit of the CI job, and a wait that goes past it fails naming what it waited for.

use super::*;

/// The longest a test waits for something it started itself: a start, an answer or a stop. It
/// is the time limit of the CI job that runs the tests (`timeout-minutes: 120` of `platforms` in
/// `.github/workflows/ci.yml`), so a slow runner never ends a test with a failure before the job
/// itself would stop (CIN-3.3).
pub(super) const PATIENCE: Duration = Duration::from_hours(2);

/// How often a wait that goes on writes what it waits for, so that the log of a job stopped at
/// its time limit names it.
const REMINDER: Duration = Duration::from_secs(60);

/// The next value of `receiver`, which `what` names: waits at most [`PATIENCE`], and fails
/// naming `what` when the wait ends without it.
pub(super) fn awaited<T>(receiver: &mpsc::Receiver<T>, what: &str) -> T {
    awaited_within(receiver, what, PATIENCE, REMINDER)
}

/// The next value of `receiver`, waiting at most `patience` and writing every `reminder` to the
/// standard error, past the capture of the test harness, that the wait for `what` goes on.
fn awaited_within<T>(
    receiver: &mpsc::Receiver<T>,
    what: &str,
    patience: Duration,
    reminder: Duration,
) -> T {
    let mut waited = Duration::ZERO;
    while waited < patience {
        let slice = reminder.min(patience.saturating_sub(waited));
        match receiver.recv_timeout(slice) {
            Ok(value) => return value,
            Err(mpsc::RecvTimeoutError::Timeout) => waited += slice,
            Err(mpsc::RecvTimeoutError::Disconnected) => {
                panic!("waited for {what}: it ended without arriving")
            }
        }
        let _ = writeln!(
            std::io::stderr(),
            "still waiting for {what} after {} ms",
            waited.as_millis()
        );
    }
    panic!("waited {} ms for {what}", patience.as_millis())
}

#[test]
fn cin_3_3_the_patience_of_a_wait_is_the_time_limit_of_the_ci_job() {
    let workflow = include_str!("../../../../../.github/workflows/ci.yml");
    let platforms = workflow
        .split("\n  platforms:\n")
        .nth(1)
        .expect("the job platforms of ci.yml");
    let minutes: u64 = platforms
        .lines()
        .find_map(|line| line.trim().strip_prefix("timeout-minutes: "))
        .expect("the time limit of the job platforms")
        .parse()
        .expect("a number of minutes");
    assert_eq!(PATIENCE, Duration::from_secs(minutes * 60));
}

#[test]
fn cin_3_3_a_value_that_arrives_after_several_reminders_is_returned() {
    let (sender, receiver) = mpsc::channel();
    std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(50));
        let _ = sender.send(7);
    });
    let value = awaited_within(
        &receiver,
        "a late value",
        Duration::from_secs(60),
        Duration::from_millis(5),
    );
    assert_eq!(value, 7);
}

#[test]
#[should_panic(expected = "waited 20 ms for a value that never comes")]
fn cin_3_3_a_wait_past_its_patience_fails_naming_what_it_waited_for() {
    let (_sender, receiver) = mpsc::channel::<()>();
    awaited_within(
        &receiver,
        "a value that never comes",
        Duration::from_millis(20),
        Duration::from_millis(5),
    );
}

#[test]
#[should_panic(expected = "waited for a value whose sender stopped: it ended without arriving")]
fn cin_3_3_a_wait_whose_sender_stops_fails_naming_what_it_waited_for() {
    let (sender, receiver) = mpsc::channel::<()>();
    drop(sender);
    awaited_within(
        &receiver,
        "a value whose sender stopped",
        Duration::from_secs(60),
        Duration::from_millis(5),
    );
}
