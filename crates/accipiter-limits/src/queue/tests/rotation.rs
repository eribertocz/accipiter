//! The rotation between the lanes that wait for more than one source (LIM-9.1).

use super::*;

// Covers: behavior/limits/circuit-breaker.md#11
#[test]
fn lim_9_1_a_lane_that_uses_one_of_its_sources_still_gets_its_turn_at_the_other() {
    let world = world(
        &["screen", "external"],
        4,
        &[("one", Some(1)), ("ten", Some(10))],
    );
    let mut running = world.runs("a", &["one"]);
    let mut order = Vec::new();
    let mut both = world.waits("a", "screen", &["one", "ten"]);
    let mut first = world.waits("b", "external", &["one"]);
    for _ in 0..6 {
        // The lane goes on using the source that has places left.
        drop(world.runs("c", &["ten"]));
        drop(running);
        running = match (received(&mut both), received(&mut first)) {
            (Some(Ok(turn)), None) => {
                order.push("screen");
                both = world.waits("a", "screen", &["one", "ten"]);
                turn
            }
            (None, Some(Ok(turn))) => {
                order.push("external");
                first = world.waits("b", "external", &["one"]);
                turn
            }
            other => panic!("{other:?}"),
        };
    }
    let turns = ["external", "screen"];
    assert_eq!(order, [turns, turns, turns].concat());
}

#[test]
fn lim_9_1_a_source_with_places_left_does_not_change_the_turns_at_the_one_without() {
    let world = world(
        &["screen", "external"],
        4,
        &[("one", Some(1)), ("ten", Some(10))],
    );
    let running = world.runs("a", &["one"]);
    let mut alone = world.waits("a", "external", &["one"]);
    drop(running);
    let running = received(&mut alone);
    assert!(matches!(running, Some(Ok(_))));
    // The lane never read the second source, but it had the last turn at the first.
    let mut again = world.waits("a", "external", &["one", "ten"]);
    let mut other = world.waits("a", "screen", &["one"]);
    drop(running);
    assert!(received(&mut again).is_none());
    assert!(matches!(received(&mut other), Some(Ok(_))));
}

#[test]
fn lim_9_1_a_recent_turn_at_one_full_source_does_not_delay_the_turn_at_another() {
    let lanes = ["screen", "external", "agents"];
    let world = world(&lanes, 4, &[("one", Some(1)), ("two", Some(1))]);
    let holds_one = world.runs("a", &["one"]);
    let mut other = world.waits("b", "external", &["one"]);
    drop(holds_one);
    let holds_one = received(&mut other);
    assert!(matches!(holds_one, Some(Ok(_))));
    let holds_two = world.runs("c", &["two"]);
    let mut both = world.waits("b", "agents", &["one", "two"]);
    drop((holds_one, holds_two));
    let running = received(&mut both);
    assert!(matches!(running, Some(Ok(_))));
    let mut first = world.waits("a", "screen", &["one", "two"]);
    let mut second = world.waits("b", "external", &["one"]);
    let mut third = world.waits("b", "agents", &["two"]);
    drop(running);
    let running = received(&mut first);
    assert!(matches!(running, Some(Ok(_))));
    assert!(received(&mut second).is_none());
    assert!(received(&mut third).is_none());
}
