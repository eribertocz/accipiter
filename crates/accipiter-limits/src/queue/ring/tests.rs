use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::sync::Arc;

use accipiter_ports::{Randomness, SeededRandomness};

use super::*;
use crate::testing::{sources, user};

fn free(_sources: &BTreeSet<String>) -> bool {
    true
}

fn none() -> Sources {
    Arc::default()
}

fn turn(ring: &mut Ring<&'static str>) -> Option<&'static str> {
    let place = ring.next(free)?;
    ring.serve(&place)
}

// Covers: behavior/limits/lanes-and-fairness.md#24
#[test]
fn lim_5_3_and_5_4_turns_alternate_among_users_and_keep_the_order_of_each() {
    let mut ring = Ring::default();
    for (who, request) in [
        ("a", "a1"),
        ("a", "a2"),
        ("a", "a3"),
        ("b", "b1"),
        ("b", "b2"),
    ] {
        ring.push(user(who, "screen"), none(), request);
    }
    let served: Vec<_> = std::iter::from_fn(|| turn(&mut ring)).collect();
    assert_eq!(served, ["a1", "b1", "a2", "b2", "a3"]);
    assert_eq!(ring.length(), 0);
}

// Covers: behavior/limits/lanes-and-fairness.md#7
#[test]
fn lim_5_3_one_request_waits_one_turn_of_a_user_with_a_hundred() {
    let mut ring = Ring::default();
    for _ in 0..100 {
        ring.push(user("many", "screen"), none(), "many");
    }
    ring.push(user("one", "screen"), none(), "one");
    assert_eq!(
        [turn(&mut ring), turn(&mut ring)],
        [Some("many"), Some("one")]
    );
}

// Covers: behavior/limits/lanes-and-fairness.md#25
#[test]
fn lim_5_3_a_user_who_joins_again_after_each_request_waits_one_turn_each_time() {
    let mut ring = Ring::default();
    for _ in 0..50 {
        ring.push(user("many", "screen"), none(), "many");
    }
    for _ in 0..20 {
        ring.push(user("one", "screen"), none(), "one");
        let turns = [turn(&mut ring), turn(&mut ring)];
        assert!(turns.contains(&Some("one")), "{turns:?}");
    }
}

#[test]
fn lim_5_4_a_request_that_cannot_run_does_not_hold_back_the_ones_after_it() {
    let mut ring = Ring::default();
    let slow = Arc::new(sources(&["slow"]));
    let fast = Arc::new(sources(&["fast"]));
    ring.push(user("a", "screen"), Arc::clone(&slow), "a slow");
    ring.push(user("a", "screen"), Arc::clone(&fast), "a fast 1");
    ring.push(user("a", "screen"), fast, "a fast 2");
    ring.push(user("b", "screen"), slow, "b slow");
    let runs = |sources: &BTreeSet<String>| !sources.contains("slow");
    let place = ring.next(runs).unwrap();
    assert_eq!(ring.serve(&place), Some("a fast 1"));
    let place = ring.next(runs).unwrap();
    assert_eq!(ring.serve(&place), Some("a fast 2"));
    assert_eq!(ring.next(runs), None);
    // `b`, passed over, kept its place: it is before `a`, which had its turns.
    assert_eq!(
        [turn(&mut ring), turn(&mut ring)],
        [Some("b slow"), Some("a slow")]
    );
}

#[test]
fn lim_8_2_a_request_withdrawn_leaves_the_queue_and_its_user_keeps_its_place() {
    let mut ring = Ring::default();
    let first = ring.push(user("a", "screen"), none(), "a1");
    ring.push(user("a", "screen"), none(), "a2");
    let only = ring.push(user("b", "screen"), none(), "b1");
    assert_eq!(ring.withdraw(&first), Some("a1"));
    assert_eq!(ring.withdraw(&first), None, "once");
    assert_eq!(ring.withdraw(&only), Some("b1"));
    assert_eq!(ring.length(), 1);
    assert_eq!([turn(&mut ring), turn(&mut ring)], [Some("a2"), None]);
}

#[test]
fn lim_9_2_every_reader_of_a_source_is_withdrawn_at_once() {
    let mut ring = Ring::default();
    let both = Arc::new(sources(&["gold", "silver"]));
    ring.push(user("a", "screen"), both, "both");
    ring.push(user("a", "screen"), none(), "none");
    ring.push(user("b", "screen"), Arc::new(sources(&["gold"])), "gold");
    let mut withdrawn = ring.withdraw_readers("gold");
    withdrawn.sort_unstable();
    assert_eq!(withdrawn, ["both", "gold"]);
    assert_eq!(ring.length(), 1);
}

/// Random numbers below a bound, always the same for one seed.
struct Numbers(SeededRandomness);

impl Numbers {
    fn below(&self, bound: usize) -> usize {
        let mut bytes = [0; 4];
        self.0.fill(&mut bytes).unwrap();
        usize::try_from(u32::from_le_bytes(bytes)).unwrap() % bound
    }
}

/// The ring as LIM-5.3 and LIM-5.4 state it, without any care for the cost.
#[derive(Default)]
struct Model(VecDeque<(usize, VecDeque<usize>)>);

impl Model {
    fn push(&mut self, user: usize, request: usize) {
        match self.0.iter_mut().find(|(other, _)| *other == user) {
            Some((_, requests)) => requests.push_back(request),
            None => self.0.push_back((user, VecDeque::from([request]))),
        }
    }

    fn turn(&mut self) -> Option<(usize, usize)> {
        let (user, mut requests) = self.0.pop_front()?;
        let request = requests.pop_front()?;
        if !requests.is_empty() {
            self.0.push_back((user, requests));
        }
        Some((user, request))
    }

    fn withdraw(&mut self, user: usize, request: usize) {
        for (other, requests) in &mut self.0 {
            if *other == user {
                requests.retain(|kept| *kept != request);
            }
        }
        self.0.retain(|(_, requests)| !requests.is_empty());
    }
}

/// The most users of a generated order.
const MOST_USERS: usize = 8;

/// One order of arrivals, turns and withdrawals, over the ring and over its model.
#[derive(Default)]
struct Order {
    ring: Ring<usize>,
    model: Model,
    /// The requests in the queue, with their user.
    places: BTreeMap<usize, (usize, Place)>,
    ended: BTreeSet<usize>,
    /// The turns given to others while a user had something queued, by user.
    waited: BTreeMap<usize, usize>,
    arrived: usize,
}

impl Order {
    fn arrive(&mut self, who: usize) {
        let asking = user(&who.to_string(), "screen");
        let place = self.ring.push(asking, none(), self.arrived);
        self.model.push(who, self.arrived);
        self.places.insert(self.arrived, (who, place));
        self.waited.entry(who).or_insert(0);
        self.arrived += 1;
    }

    fn waits(&self, who: usize) -> bool {
        self.places.values().any(|(other, _)| *other == who)
    }

    fn withdraw(&mut self, at: usize) {
        let request = *self.places.keys().nth(at).unwrap();
        let (who, place) = self.places.remove(&request).unwrap();
        assert_eq!(self.ring.withdraw(&place), Some(request));
        self.model.withdraw(who, request);
        assert!(self.ended.insert(request));
        if !self.waits(who) {
            self.waited.remove(&who);
        }
    }

    /// Gives one turn, to the request the model gives it to; false when nobody waits.
    fn turn(&mut self) -> bool {
        let expected = self.model.turn();
        let place = self.ring.next(free);
        let served = place.and_then(|place| self.ring.serve(&place));
        assert_eq!(served, expected.map(|(_, request)| request));
        let Some((who, request)) = expected else {
            return false;
        };
        assert!(self.ended.insert(request), "served twice");
        self.places.remove(&request);
        let turns = self.waited.remove(&who).unwrap();
        assert!(turns < MOST_USERS, "at most one turn of each other user");
        for turns in self.waited.values_mut() {
            *turns += 1;
        }
        if self.waits(who) {
            self.waited.insert(who, 0);
        }
        true
    }
}

/// One generated order of `seed`, with up to eight users.
fn check_order(seed: u64) {
    let numbers = Numbers(SeededRandomness::new(seed));
    let users = 1 + numbers.below(MOST_USERS);
    let mut order = Order::default();
    for _ in 0..=numbers.below(120) {
        match numbers.below(5) {
            0 | 1 => order.arrive(numbers.below(users)),
            2 if !order.places.is_empty() => order.withdraw(numbers.below(order.places.len())),
            _ => {
                order.turn();
            }
        }
    }
    while order.turn() {}
    assert_eq!(order.ended.len(), order.arrived, "none lost, seed {seed}");
}

#[test]
fn lim_5_3_no_user_waits_more_than_a_turn_of_each_other_and_none_is_lost_or_served_twice() {
    for seed in 0..512 {
        check_order(seed);
    }
}

#[test]
fn lim_11_2_the_position_is_the_turns_given_before_if_nobody_else_comes() {
    for seed in 0..256 {
        let numbers = Numbers(SeededRandomness::new(seed));
        let mut ring = Ring::default();
        let requests = 1 + numbers.below(40);
        let mut places = Vec::new();
        for request in 0..requests {
            let who = user(&numbers.below(6).to_string(), "screen");
            places.push(ring.push(who, none(), request));
            if numbers.below(4) == 0 {
                let served = ring.next(free).and_then(|place| ring.serve(&place));
                assert!(served.is_some());
            }
        }
        let told: Vec<_> = places.iter().map(|place| ring.position(place)).collect();
        for turn in 1.. {
            let Some(place) = ring.next(free) else { break };
            let served = ring.serve(&place).unwrap();
            assert_eq!(told[served], Some(turn), "seed {seed}");
        }
    }
}

#[test]
fn lim_5_3_the_choice_of_the_next_looks_at_each_waiting_user_once() {
    let mut ring = Ring::default();
    let slow = Arc::new(sources(&["slow"]));
    for request in 0..10_000 {
        let who = user(&(request % 7).to_string(), "screen");
        ring.push(who, Arc::clone(&slow), request);
    }
    let looked = std::cell::Cell::new(0);
    let chosen = ring.next(|_| {
        looked.set(looked.get() + 1);
        false
    });
    assert_eq!((chosen, looked.get()), (None, 7));
}
