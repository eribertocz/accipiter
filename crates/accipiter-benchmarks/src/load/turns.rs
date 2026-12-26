//! The turns each user waited in a lane (LIM-5.3), from the order of the records of the audit log:
//! the server wrote it, so no clock takes part. A request waits from its start record to its end
//! record, and each end record of a request that ran is a turn that was served.

use std::collections::BTreeSet;

/// A request that ran in the lane: its user, and the numbers of its records in the chain.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Served {
    /// The user.
    pub user: String,
    /// The number of its start record.
    pub start: u64,
    /// The number of its end record.
    pub end: u64,
}

/// The longest wait of the lane against its limit.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Wait {
    /// The user who waited.
    pub user: String,
    /// The turns of other users served while that user waited for the next of its own.
    pub turns: u64,
    /// The users who waited meanwhile, with that one: the turns LIM-5.3 allows.
    pub users: u64,
}

/// The wait of each request of `served` for its turn, or for the next of its user's.
#[must_use]
pub fn waits(served: &[Served]) -> Vec<Wait> {
    let wait = |request: &Served| {
        let own = served.iter().filter(|other| other.user == request.user);
        let previous = own.map(|other| other.end).filter(|end| *end < request.end);
        let from = previous.max().unwrap_or_default().max(request.start);
        let others = || served.iter().filter(|other| other.user != request.user);
        let turns = others().filter(|other| other.end > from && other.end < request.end);
        let users: BTreeSet<&str> = others()
            .filter(|other| other.end > from && other.start < request.end)
            .map(|other| other.user.as_str())
            .collect();
        Wait {
            user: request.user.clone(),
            turns: count(turns.count()),
            users: count(users.len()) + 1,
        }
    };
    served.iter().map(wait).collect()
}

/// The wait of `waits` that goes furthest over its limit, or is nearest to it.
#[must_use]
pub fn longest(waits: &[Wait]) -> Option<&Wait> {
    let over = |wait: &&Wait| i128::from(wait.turns) - i128::from(wait.users);
    waits.iter().max_by_key(over)
}

fn count(number: usize) -> u64 {
    u64::try_from(number).unwrap_or(u64::MAX)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The requests of `order`, each letter a user, that all start together and end in that order.
    fn served(order: &str) -> Vec<Served> {
        let requests = order.chars().zip(1..);
        requests
            .map(|(user, position)| Served {
                user: user.to_string(),
                start: position,
                end: 1_000 + position,
            })
            .collect()
    }

    #[test]
    fn lim_5_3_a_ring_serves_each_user_within_as_many_turns_as_users() {
        let waits = waits(&served("abcabcaaaa"));
        let longest = longest(&waits).unwrap();
        assert!(longest.turns < longest.users, "{longest:?}");
    }

    #[test]
    fn lim_5_3_a_plain_queue_makes_a_user_wait_more_turns_than_users() {
        let waits = waits(&served("aaaaaaaaab"));
        let longest = longest(&waits).unwrap();
        let (user, turns, users) = (longest.user.as_str(), longest.turns, longest.users);
        assert_eq!((user, turns, users), ("b", 9, 2));
    }

    #[test]
    fn lim_5_3_a_user_waits_from_its_previous_turn_or_from_its_request() {
        let mut requests = served("abba");
        requests[3].start = 1_002;
        let waits = waits(&requests);
        assert_eq!(waits[3].turns, 1, "b was served before a asked again");
        assert_eq!(waits[2].turns, 0, "the turn before was its own");
    }
}
