//! The queue of one lane: a ring of users in the order in which they joined it, and the requests
//! of each in their order of arrival (LIM-5.3, LIM-5.4).
//!
//! The requests of a user are kept apart by the sources they read, so that the next one that can
//! run is found without passing over those that wait for a busy source: the choice looks at each
//! waiting user once, and at each set of sources of that user once, however many requests wait
//! (ENG-7.4).

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use accipiter_ports::LimitedUser;

/// The sources a request reads.
pub type Sources = Arc<BTreeSet<String>>;

/// Where a request is in a ring.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Place {
    user: LimitedUser,
    sources: Sources,
    arrival: u64,
}

impl Place {
    /// The sources the request reads.
    pub const fn sources(&self) -> &Sources {
        &self.sources
    }
}

/// The requests of one user.
#[derive(Debug)]
struct Waiting<T> {
    user: LimitedUser,
    by_sources: BTreeMap<Sources, BTreeMap<u64, T>>,
    /// The arrivals of them all, by which their order is known.
    arrivals: BTreeSet<u64>,
}

/// The requests of a lane that wait, each with what it is known by, a `T`.
#[derive(Debug)]
pub struct Ring<T> {
    /// The users with something queued, by the turn at which they joined the end of the ring.
    users: BTreeMap<u64, Waiting<T>>,
    joined: BTreeMap<LimitedUser, u64>,
    /// The next number of an arrival or of a joining.
    next: u64,
    length: u64,
}

impl<T> Default for Ring<T> {
    fn default() -> Self {
        Self {
            users: BTreeMap::new(),
            joined: BTreeMap::new(),
            next: 0,
            length: 0,
        }
    }
}

impl<T> Ring<T> {
    /// The number of requests that wait.
    pub const fn length(&self) -> u64 {
        self.length
    }

    /// Queues `request` of `user`, which reads `sources`. A user with nothing queued joins at the
    /// end of the ring (LIM-5.3).
    pub fn push(&mut self, user: LimitedUser, sources: Sources, request: T) -> Place {
        let arrival = self.number();
        let joined = match self.joined.get(&user) {
            Some(joined) => *joined,
            None => self.join(Waiting {
                user: user.clone(),
                by_sources: BTreeMap::new(),
                arrivals: BTreeSet::new(),
            }),
        };
        if let Some(waiting) = self.users.get_mut(&joined) {
            waiting.arrivals.insert(arrival);
            let alike = waiting.by_sources.entry(Arc::clone(&sources)).or_default();
            alike.insert(arrival, request);
            self.length += 1;
        }
        Place {
            user,
            sources,
            arrival,
        }
    }

    /// The request the next turn serves: the oldest that can run of the first user of the ring
    /// with one, when `can_run` tells which sources let a request run (LIM-5.3, LIM-5.4, LIM-9.1).
    pub fn next(&self, mut can_run: impl FnMut(&BTreeSet<String>) -> bool) -> Option<Place> {
        self.users.values().find_map(|waiting| {
            let runs = waiting
                .by_sources
                .iter()
                .filter(|(sources, _)| can_run(sources));
            let oldest = runs.filter_map(|(sources, requests)| {
                let (arrival, _) = requests.first_key_value()?;
                Some((*arrival, sources))
            });
            let (arrival, sources) = oldest.min_by_key(|(arrival, _)| *arrival)?;
            Some(Place {
                user: waiting.user.clone(),
                sources: Arc::clone(sources),
                arrival,
            })
        })
    }

    /// Serves the request at `place`: it leaves the queue, and its user goes to the end of the
    /// ring, or leaves it with nothing else queued (LIM-5.3).
    pub fn serve(&mut self, place: &Place) -> Option<T> {
        let request = self.withdraw(place)?;
        if let Some(joined) = self.joined.remove(&place.user)
            && let Some(waiting) = self.users.remove(&joined)
        {
            self.join(waiting);
        }
        Some(request)
    }

    /// Withdraws the request at `place` without a turn: its user keeps its place in the ring
    /// while something else of it is queued.
    pub fn withdraw(&mut self, place: &Place) -> Option<T> {
        let joined = *self.joined.get(&place.user)?;
        let waiting = self.users.get_mut(&joined)?;
        let alike = waiting.by_sources.get_mut(&place.sources)?;
        let request = alike.remove(&place.arrival)?;
        if alike.is_empty() {
            waiting.by_sources.remove(&place.sources);
        }
        waiting.arrivals.remove(&place.arrival);
        self.length -= 1;
        if waiting.arrivals.is_empty() {
            self.users.remove(&joined);
            self.joined.remove(&place.user);
        }
        Some(request)
    }

    /// Withdraws every request that reads `source`.
    pub fn withdraw_readers(&mut self, source: &str) -> Vec<T> {
        let readers: Vec<Place> = self
            .users
            .values()
            .flat_map(|waiting| {
                let read = waiting
                    .by_sources
                    .iter()
                    .filter(|(sources, _)| sources.contains(source));
                read.flat_map(|(sources, requests)| {
                    requests.keys().map(|arrival| Place {
                        user: waiting.user.clone(),
                        sources: Arc::clone(sources),
                        arrival: *arrival,
                    })
                })
            })
            .collect();
        readers
            .iter()
            .filter_map(|place| self.withdraw(place))
            .collect()
    }

    /// The turns of the ring given before that of the request at `place`, plus 1, if nobody else
    /// comes (LIM-11.2): those of its user before it, and as many of each other user, plus one of
    /// those who are before it in the ring.
    pub fn position(&self, place: &Place) -> Option<u64> {
        let own = self.joined.get(&place.user)?;
        let waiting = self.users.get(own)?;
        if !waiting.arrivals.contains(&place.arrival) {
            return None;
        }
        let before = waiting.arrivals.range(..place.arrival).count();
        let others = self.users.iter().filter(|(joined, _)| *joined != own);
        let turns = others.map(|(joined, other)| {
            let given = before + usize::from(joined < own);
            other.arrivals.len().min(given)
        });
        let turns = before + turns.sum::<usize>() + 1;
        Some(u64::try_from(turns).unwrap_or(u64::MAX))
    }

    /// Puts `waiting` at the end of the ring.
    fn join(&mut self, waiting: Waiting<T>) -> u64 {
        let joined = self.number();
        self.joined.insert(waiting.user.clone(), joined);
        self.users.insert(joined, waiting);
        joined
    }

    const fn number(&mut self) -> u64 {
        self.next += 1;
        self.next
    }
}

#[cfg(test)]
mod tests;
