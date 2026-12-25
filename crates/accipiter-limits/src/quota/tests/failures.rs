//! The objects of the counts when the work place fails, when a write loses, and when an object is
//! gone or malformed (LIM-4.4a, LIM-4.5).

use super::*;

#[tokio::test]
async fn lim_4_4a_a_write_whose_answer_is_lost_loses_no_count() {
    let work = Shared::default();
    let replica = Replica::start(&work, &noon(), "a");
    let ana = user("ana", "screen");
    for seconds in [2, 3] {
        replica.run(&ana, seconds);
        work.0.loses_answers.store(true, Ordering::SeqCst);
        replica.sharing.advance().await;
        work.0.loses_answers.store(false, Ordering::SeqCst);
        replica.run(&ana, 1);
        replica.sharing.advance().await;
    }
    let text = work.0.text(TODAY).unwrap();
    assert!(text.contains(":7000"), "{text}");
}

#[tokio::test]
async fn lim_4_4a_a_write_that_always_loses_is_told_and_done_the_next_time() {
    let work = Shared::default();
    let replica = Replica::start(&work, &noon(), "a");
    replica.run(&user("ana", "screen"), 2);
    work.0.loses_races.store(true, Ordering::SeqCst);
    replica.sharing.advance().await;
    assert_eq!(work.0.text(TODAY), None);
    let told = replica.told.lock().unwrap().clone();
    let left_out = format!("a count of the daily quota is left out: not written: {TODAY}");
    assert_eq!(told, [left_out]);
    work.0.loses_races.store(false, Ordering::SeqCst);
    replica.sharing.advance().await;
    assert!(work.0.text(TODAY).unwrap().contains(":2000"));
}

#[tokio::test]
async fn lim_4_4a_an_object_that_someone_deleted_is_written_whole_again() {
    let work = Shared::default();
    let replica = Replica::start(&work, &noon(), "a");
    let ana = user("ana", "screen");
    replica.run(&ana, 2);
    replica.sharing.advance().await;
    work.0.remove(TODAY);
    replica.run(&ana, 3);
    replica.sharing.advance().await;
    let text = work.0.text(TODAY).unwrap();
    assert!(text.contains(":5000"), "{text}");
}

#[tokio::test]
async fn lim_4_4a_an_object_that_cannot_be_read_is_told_and_one_of_another_name_is_ignored() {
    let (work, clock) = (Shared::default(), noon());
    let [one, other] = ["a", "b"].map(|name| Replica::start(&work, &clock, name));
    let ana = user("ana", "screen");
    one.run(&ana, 5);
    one.sharing.advance().await;
    let foreign = "limits/quota/notes.txt";
    work.0.put(foreign, b"kept".to_vec());
    *work.0.unreadable.lock().unwrap() = Some(TODAY.to_owned());
    other.sharing.advance().await;
    assert_eq!(other.used(&ana), Some(0));
    let told = other.told.lock().unwrap().clone();
    let left_out = format!("a count of the daily quota is left out: not read: {TODAY}");
    assert_eq!(told, [left_out]);
    *work.0.unreadable.lock().unwrap() = None;
    other.sharing.advance().await;
    assert_eq!(other.used(&ana), Some(5));
    assert_eq!(work.0.text(foreign).as_deref(), Some("kept"));
}

#[tokio::test]
async fn lim_4_4a_a_malformed_object_is_left_out_and_the_others_count() {
    let (work, clock) = (Shared::default(), noon());
    let [one, other] = ["a", "b"].map(|name| Replica::start(&work, &clock, name));
    let ana = user("ana", "screen");
    work.0.put("limits/quota/2026-12-25/0.json", b"{".to_vec());
    one.run(&ana, 5);
    one.sharing.advance().await;
    other.sharing.advance().await;
    assert_eq!(other.used(&ana), Some(5));
    work.0.put(TODAY, b"[]".to_vec());
    other.sharing.advance().await;
    assert_eq!(other.used(&ana), Some(5), "what was read of it before");
    let told = other.told.lock().unwrap().clone();
    let left_out = |key: &str| format!("a count of the daily quota is left out: malformed: {key}");
    let keys = ["limits/quota/2026-12-25/0.json", TODAY];
    assert_eq!(told, keys.map(left_out), "each object is told once");
}
