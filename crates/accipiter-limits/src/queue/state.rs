//! What the decisions of the queue are taken from: the lanes with their processes and rings, and
//! the sources with their places and circuit breakers. Nothing here waits or tells anybody.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use accipiter_ports::{
    AlarmChange, CircuitChange, CircuitStatus, Lane, LimitRejection, LimitedUser, MonotonicInstant,
    SourceAnswer,
};

use super::answer::Answer;
use super::circuit::Circuit;
use super::ring::{Place, Ring, Sources};
use super::{Gifts, Occupancy, Taken};
use crate::{CircuitSettings, LaneSettings, LimitsSettings};

/// A request that waits: its number, who is told, and since when.
#[derive(Debug)]
pub(super) struct Waiter {
    pub(super) number: u64,
    pub(super) answer: Answer,
    pub(super) since: MonotonicInstant,
}

/// The worker processes and the queue of one lane.
struct LaneQueue {
    lane: Lane,
    settings: LaneSettings,
    busy: u64,
    ring: Ring<Waiter>,
}

impl LaneQueue {
    const fn has_free_process(&self) -> bool {
        self.busy < self.settings.workers.get()
    }
}

/// The places and the circuit breaker of one source.
#[derive(Default)]
struct Source {
    /// Its maximum of simultaneous queries, when it declares one (LIM-9.1).
    maximum: Option<u64>,
    running: u64,
    circuit: Circuit,
    /// The number of the last turn each lane took of it: the lane that took one longest ago is
    /// the next in the rotation (LIM-9.1).
    served: BTreeMap<usize, u64>,
}

impl Source {
    fn has_place(&self) -> bool {
        self.maximum.is_none_or(|maximum| self.running < maximum)
    }
}

/// The lanes and the sources of a replica.
pub(super) struct State {
    lanes: Vec<LaneQueue>,
    sources: BTreeMap<String, Source>,
    circuit: CircuitSettings,
    /// The last number given to a request or to a turn.
    last: u64,
}

impl State {
    pub(super) fn new(settings: &LimitsSettings) -> Self {
        let lanes = settings.lanes.iter().map(|(lane, settings)| LaneQueue {
            lane: lane.clone(),
            settings: *settings,
            busy: 0,
            ring: Ring::default(),
        });
        let sources = settings.sources.iter().map(|(name, maximum)| {
            let source = Source {
                maximum: maximum.map(std::num::NonZeroU64::get),
                ..Source::default()
            };
            (name.clone(), source)
        });
        Self {
            lanes: lanes.collect(),
            sources: sources.collect(),
            circuit: settings.circuit,
            last: 0,
        }
    }

    pub(super) const fn lanes(&self) -> usize {
        self.lanes.len()
    }

    pub(super) fn name(&self, lane: usize) -> Option<&Lane> {
        self.lanes.get(lane).map(|queue| &queue.lane)
    }

    /// The index of `lane` and its settings, when it has worker processes.
    pub(super) fn find(&self, lane: &Lane) -> Option<(usize, LaneSettings)> {
        let index = self.lanes.iter().position(|queue| queue.lane == *lane)?;
        Some((index, self.lanes.get(index)?.settings))
    }

    pub(super) fn occupancy(&self, lane: usize) -> Occupancy {
        self.lanes.get(lane).map_or(
            Occupancy { busy: 0, queued: 0 },
            |LaneQueue { busy, ring, .. }| Occupancy {
                busy: *busy,
                queued: ring.length(),
            },
        )
    }

    /// The circuit breaker of each source at `now`, by name.
    pub(super) fn circuits(&self, now: MonotonicInstant) -> Vec<CircuitStatus> {
        let status = |(name, source): (&String, &Source)| CircuitStatus {
            source: name.clone(),
            retry_after_seconds: source.circuit.retry_after_seconds(now, &self.circuit),
        };
        self.sources.iter().map(status).collect()
    }

    /// Whether the circuit breakers of `sources` let a request in at `now` (LIM-9.2, LIM-9.3).
    ///
    /// # Errors
    ///
    /// [`LimitRejection::SourceCircuitOpen`] with the longest of their waits.
    pub(super) fn let_in(
        &self,
        sources: &BTreeSet<String>,
        now: MonotonicInstant,
    ) -> Result<(), LimitRejection> {
        let refusing = self
            .read(sources)
            .filter(|source| !source.circuit.lets_in(now, &self.circuit));
        let waits =
            refusing.filter_map(|source| source.circuit.retry_after_seconds(now, &self.circuit));
        waits.max().map_or(Ok(()), |retry_after_seconds| {
            Err(LimitRejection::SourceCircuitOpen {
                retry_after_seconds,
            })
        })
    }

    /// Whether a query of `lane` that reads `sources` can run now: a process of the lane is free,
    /// and so is a place in each source (LIM-5.1, LIM-9.1a).
    pub(super) fn can_run(&self, lane: usize, sources: &BTreeSet<String>) -> bool {
        self.lanes
            .get(lane)
            .is_some_and(LaneQueue::has_free_process)
            && self.have_places(sources)
    }

    fn have_places(&self, sources: &BTreeSet<String>) -> bool {
        self.read(sources).all(Source::has_place)
    }

    /// The known sources among `sources`; one that is not known was never read, nor has a maximum.
    fn read<'a>(&'a self, sources: &'a BTreeSet<String>) -> impl Iterator<Item = &'a Source> {
        sources.iter().filter_map(|name| self.sources.get(name))
    }

    /// Lets in a new request that reads `sources`, which is the probe of each of them whose
    /// circuit breaker is open, and gives its number.
    pub(super) fn admit(&mut self, sources: &BTreeSet<String>) -> u64 {
        let number = self.number();
        for name in sources {
            let source = self.sources.entry(name.clone()).or_default();
            source.circuit.let_in(number);
        }
        number
    }

    /// The request `number`, which reads `sources`, takes a process of `lane` and a place in each
    /// source.
    pub(super) fn take(&mut self, number: u64, lane: usize, sources: &Sources) -> Taken {
        if let Some(queue) = self.lanes.get_mut(lane) {
            queue.busy += 1;
        }
        let turn = self.number();
        for name in sources.iter() {
            let source = self.sources.entry(name.clone()).or_default();
            source.running += 1;
            source.served.insert(lane, turn);
        }
        Taken {
            number,
            lane,
            sources: Arc::clone(sources),
        }
    }

    /// Queues `waiter` of `user`, which reads `sources`, in `lane`.
    pub(super) fn queue(
        &mut self,
        lane: usize,
        user: &LimitedUser,
        sources: &Sources,
        waiter: Waiter,
    ) -> Option<Place> {
        let queue = self.lanes.get_mut(lane)?;
        Some(queue.ring.push(user.clone(), Arc::clone(sources), waiter))
    }

    /// The position of the request at `place` in the queue of `lane` (LIM-11.2).
    pub(super) fn position(&self, lane: usize, place: &Place) -> Option<u64> {
        self.lanes.get(lane)?.ring.position(place)
    }

    /// Withdraws the request at `place` of the queue of `lane`, if it still waits; if it was a
    /// probe, the next request is (LIM-9.3).
    pub(super) fn withdraw(&mut self, lane: usize, place: &Place) -> Option<Waiter> {
        let waiter = self.lanes.get_mut(lane)?.ring.withdraw(place)?;
        self.untold(waiter.number);
        Some(waiter)
    }

    /// Frees what `taken` took.
    pub(super) fn give_back(&mut self, taken: &Taken) {
        if let Some(queue) = self.lanes.get_mut(taken.lane) {
            queue.busy = queue.busy.saturating_sub(1);
        }
        for name in taken.sources.iter() {
            if let Some(source) = self.sources.get_mut(name) {
                source.running = source.running.saturating_sub(1);
            }
        }
    }

    /// Learns `answer` of the sources of `taken` at `now` (LIM-9.2 to LIM-9.4). Returns the
    /// circuit breakers that opened or closed, and the rejection of every request that waited for
    /// one that opened.
    pub(super) fn told(
        &mut self,
        taken: &Taken,
        answer: &SourceAnswer,
        now: MonotonicInstant,
    ) -> (Vec<CircuitChange>, Gifts) {
        match answer {
            SourceAnswer::Answered => (self.answered(&taken.sources), Gifts::new()),
            SourceAnswer::Untold => {
                self.untold(taken.number);
                Default::default()
            }
            SourceAnswer::Unavailable(named) => {
                let failed = named.clone().or_else(|| only(&taken.sources).cloned());
                let told = failed.map(|name| self.failed(name, taken.number, now));
                // The other sources of the query told nothing.
                self.untold(taken.number);
                told.unwrap_or_default()
            }
        }
    }

    /// Every source of `sources` answered.
    fn answered(&mut self, sources: &BTreeSet<String>) -> Vec<CircuitChange> {
        let mut changes = Vec::new();
        for name in sources {
            let source = self.sources.get_mut(name);
            if source.is_some_and(|source| source.circuit.answered()) {
                let alarm = (self.open_circuits() == 0).then_some(AlarmChange::Closed);
                changes.push(CircuitChange {
                    source: name.clone(),
                    opened: false,
                    alarm,
                });
            }
        }
        changes
    }

    /// The source `name` failed the request `number` at `now`.
    fn failed(
        &mut self,
        name: String,
        number: u64,
        now: MonotonicInstant,
    ) -> (Vec<CircuitChange>, Gifts) {
        let source = self.sources.entry(name.clone()).or_default();
        if !source.circuit.failed(number, now, &self.circuit) {
            return Default::default();
        }
        let retry_after_seconds = source.circuit.retry_after_seconds(now, &self.circuit);
        let mut refused = Vec::new();
        for queue in &mut self.lanes {
            refused.extend(queue.ring.withdraw_readers(&name));
        }
        for waiter in &refused {
            self.untold(waiter.number);
        }
        let rejection = LimitRejection::SourceCircuitOpen {
            retry_after_seconds: retry_after_seconds.unwrap_or(1),
        };
        let refused = refused.into_iter();
        let gifts = refused.map(|waiter| (waiter.answer, Err(rejection)));
        let alarm = (self.open_circuits() == 1).then_some(AlarmChange::Opened);
        let change = CircuitChange {
            source: name,
            opened: true,
            alarm,
        };
        (vec![change], gifts.collect())
    }

    /// The request `number` told nothing of any source.
    fn untold(&mut self, number: u64) {
        for source in self.sources.values_mut() {
            source.circuit.untold(number);
        }
    }

    fn open_circuits(&self) -> usize {
        let circuits = self.sources.values().map(|source| &source.circuit);
        circuits.filter(|circuit| circuit.is_open()).count()
    }

    /// Gives every turn that can be given, each to the next request of its lane (LIM-5.3,
    /// LIM-5.4). Among lanes whose next requests need the same places of a source, the one that
    /// took a place in it longest ago is first (LIM-9.1).
    pub(super) fn serve_waiting(&mut self) -> Vec<(Waiter, Taken)> {
        let mut served = Vec::new();
        while let Some((lane, place)) = self.next() {
            let queue = self.lanes.get_mut(lane);
            let Some(waiter) = queue.and_then(|queue| queue.ring.serve(&place)) else {
                break;
            };
            let taken = self.take(waiter.number, lane, place.sources());
            served.push((waiter, taken));
        }
        served
    }

    /// The lane and the request of the next turn, if one can be given.
    fn next(&self) -> Option<(usize, Place)> {
        let lanes = self.lanes.iter().enumerate();
        let ready = lanes.filter(|(_, queue)| queue.has_free_process());
        let mut ready: Vec<_> = ready
            .filter_map(|(lane, queue)| {
                let place = queue.ring.next(|sources| self.have_places(sources))?;
                Some((lane, place))
            })
            .collect();
        let contended = self.contended(&ready);
        let turns = ready
            .iter()
            .map(|(lane, place)| Self::oldest_turn(*lane, place.sources(), &contended));
        let first = turns.enumerate().min_by_key(|(_, turn)| *turn)?.0;
        Some(ready.swap_remove(first))
    }

    /// The sources that do not have a place left for each of the requests of `ready` that needs
    /// one: only their places are given in turn.
    fn contended(&self, ready: &[(usize, Place)]) -> BTreeMap<&String, &Source> {
        let has_places = |name: &String, source: &Source| {
            let needing = ready
                .iter()
                .filter(|(_, place)| place.sources().contains(name));
            let needed = u64::try_from(needing.count()).unwrap_or(u64::MAX);
            source
                .maximum
                .is_none_or(|maximum| needed <= maximum.saturating_sub(source.running))
        };
        let sources = self.sources.iter();
        sources
            .filter(|(name, source)| !has_places(name, source))
            .collect()
    }

    /// The oldest of the last turns that `lane` took of each source of `sources` that is
    /// `contended`; `None`, the oldest of all, when it never took one of them, or needs none. The
    /// oldest, so that what the lane took of the others never delays its turn at one.
    fn oldest_turn(
        lane: usize,
        sources: &BTreeSet<String>,
        contended: &BTreeMap<&String, &Source>,
    ) -> Option<u64> {
        let needed = sources.iter().filter_map(|name| contended.get(name));
        needed
            .map(|source| source.served.get(&lane).copied())
            .min()
            .flatten()
    }

    const fn number(&mut self) -> u64 {
        self.last += 1;
        self.last
    }
}

/// The only member of `sources`, when it has one.
fn only(sources: &BTreeSet<String>) -> Option<&String> {
    sources.first().filter(|_| sources.len() == 1)
}
