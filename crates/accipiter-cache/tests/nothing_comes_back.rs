//! Nothing that was withdrawn or purged comes back (CCH-6.3, CCH-7.4b): three replicas with
//! publications, withdrawals, purges, executions in progress, replicas that start, and stores that
//! fail, in any order, with the memory tier alone and with the shared tier too. What the test
//! knows of each answer is when its execution began.

#![cfg(test)]

mod cache_support;

use std::collections::BTreeMap;
use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::Duration;

use accipiter_ports::{
    CacheMark, Clock, DataVersion, DataVersions, MonotonicInstant, PurgeRange, ReadVersions,
    ResultCache, ResultGathering, TestClock,
};
use cache_support::events::Events;
use cache_support::replicas::{INTERVAL, World, manifest, table};
use cache_support::shared::{paused, settle};
use cache_support::store::Behavior;
use cache_support::{batch, facts, key};
use proptest::prelude::*;
use tokio::runtime::Runtime;

/// The tables of the publications.
const TABLES: [&str; 3] = ["sales", "stock", "zones"];

/// What a query reads, as a set of tables: each query is of one or two of them.
const QUERIES: [&[usize]; 4] = [&[0], &[1], &[0, 2], &[1, 2]];

/// The digits that name the publications, in order.
const DIGITS: [char; 15] = [
    '1', '2', '3', '4', '5', '6', '7', '8', '9', 'a', 'b', 'c', 'd', 'e', 'f',
];

#[derive(Debug, Clone)]
enum Step {
    /// The tables of `changed` get another version.
    Publish {
        changed: [bool; 3],
    },
    Withdraw {
        publication: usize,
    },
    Purge {
        replica: usize,
        range: usize,
        publication: usize,
    },
    /// Asks a query of a publication: from the memory, from an execution in progress, or
    /// executing.
    Ask {
        replica: usize,
        query: usize,
        publication: usize,
    },
    /// Ends the oldest execution in progress of the replica.
    End {
        replica: usize,
    },
    Pass {
        seconds: u64,
    },
    Refresh {
        replica: usize,
    },
    Restart {
        replica: usize,
    },
    DurableFails {
        replica: usize,
        fails: bool,
    },
    CatalogFails {
        manifests: bool,
        fails: bool,
    },
    Work(Work),
}

/// What happens to the work place, where the shared tier is.
#[derive(Debug, Clone)]
enum Work {
    /// Everything in the background ends.
    Settle,
    Empty,
    /// Every object there ever was is there again, over what is there.
    PutBack,
    Fails(bool),
    /// It removes nothing.
    RefusesRemovals(bool),
}

/// The steps of replicas with the shared tier.
fn sharing_step() -> impl Strategy<Value = Step> {
    let work = prop_oneof![
        6 => Just(Work::Settle),
        1 => Just(Work::Empty),
        2 => Just(Work::PutBack),
        1 => any::<bool>().prop_map(Work::Fails),
        1 => any::<bool>().prop_map(Work::RefusesRemovals),
    ];
    prop_oneof![5 => step(), 2 => work.prop_map(Step::Work)]
}

fn step() -> impl Strategy<Value = Step> {
    let replica = 0..3_usize;
    let publication = 0..DIGITS.len();
    prop_oneof![
        2 => any::<[bool; 3]>().prop_map(|changed| Step::Publish { changed }),
        2 => publication.clone().prop_map(|publication| Step::Withdraw { publication }),
        3 => (replica.clone(), 0..5_usize, publication.clone())
            .prop_map(|(replica, range, publication)| Step::Purge { replica, range, publication }),
        12 => (replica.clone(), 0..QUERIES.len(), publication)
            .prop_map(|(replica, query, publication)| Step::Ask { replica, query, publication }),
        6 => replica.clone().prop_map(|replica| Step::End { replica }),
        5 => prop::sample::select(vec![1, 15, 29, 30, 31, 60])
            .prop_map(|seconds| Step::Pass { seconds }),
        6 => replica.clone().prop_map(|replica| Step::Refresh { replica }),
        1 => replica.clone().prop_map(|replica| Step::Restart { replica }),
        2 => (replica, any::<bool>())
            .prop_map(|(replica, fails)| Step::DurableFails { replica, fails }),
        2 => any::<(bool, bool)>()
            .prop_map(|(manifests, fails)| Step::CatalogFails { manifests, fails }),
    ]
}

/// An execution in progress.
struct Execution {
    name: String,
    reads: ReadVersions,
    mark: CacheMark,
    /// The step at which it began.
    began: u64,
    gathering: Box<dyn ResultGathering>,
}

/// What makes the answers computed before it unusable.
struct Event {
    step: u64,
    at: MonotonicInstant,
    /// The replica that wrote the mark.
    purged_by: Option<usize>,
    covered: Covered,
}

enum Covered {
    All,
    Table(String),
    Versions(Vec<DataVersion>),
}

impl Covered {
    fn has(&self, versions: &DataVersions) -> bool {
        versions.as_slice().iter().any(|version| match self {
            Self::All => true,
            Self::Table(table) => version.table == *table,
            Self::Versions(covered) => covered.contains(version),
        })
    }
}

struct Model {
    world: World,
    /// Where the requests and what they leave in the background run.
    runtime: Runtime,
    /// Every object the work place ever had, by name.
    objects: BTreeMap<String, Vec<u8>>,
    clocks: Vec<Arc<TestClock>>,
    /// The versions of each publication, and what it introduced.
    publications: Vec<(Vec<DataVersion>, Vec<DataVersion>)>,
    running: Vec<Vec<Execution>>,
    events: Vec<Event>,
    withdrawn: Vec<usize>,
    /// The answers the memory gave, so that a cache that gives nothing does not pass.
    hits: usize,
    shared: usize,
    now: u64,
}

impl Model {
    /// Three replicas over `world`.
    fn new(world: World) -> Self {
        let clocks = world
            .replicas
            .iter()
            .map(|replica| Arc::clone(&replica.clock));
        let mut model = Self {
            clocks: clocks.collect(),
            world,
            runtime: paused(),
            objects: BTreeMap::new(),
            publications: Vec::new(),
            running: (0..3).map(|_| Vec::new()).collect(),
            events: Vec::new(),
            withdrawn: Vec::new(),
            hits: 0,
            shared: 0,
            now: 0,
        };
        model.publish([true; 3]);
        model
    }

    fn publish(&mut self, changed: [bool; 3]) {
        let Some(digit) = DIGITS.get(self.publications.len()) else {
            return;
        };
        let before = self
            .publications
            .last()
            .map(|(versions, _)| versions.clone());
        let mut versions = before.unwrap_or_default();
        let mut introduced = Vec::new();
        for (index, table) in TABLES
            .iter()
            .enumerate()
            .filter(|(index, _)| changed[*index])
        {
            let version = DataVersion {
                table: (*table).to_owned(),
                token: self.publications.len().to_string(),
            };
            introduced.push(version.clone());
            if index < versions.len() {
                versions[index] = version;
            } else {
                versions.push(version);
            }
        }
        let catalog = &self.world.catalog;
        catalog.publish(*digit, introduced.clone());
        self.publications.push((versions, introduced));
    }

    fn withdraw(&mut self, publication: usize) {
        let publication = publication % self.publications.len();
        if self.withdrawn.contains(&publication) {
            return;
        }
        self.withdrawn.push(publication);
        self.world.catalog.withdraw(DIGITS[publication]);
        let introduced = self.publications[publication].1.clone();
        self.event(None, Covered::Versions(introduced));
    }

    fn event(&mut self, purged_by: Option<usize>, covered: Covered) {
        self.events.push(Event {
            step: self.now,
            at: self.clocks[0].now_monotonic(),
            purged_by,
            covered,
        });
    }

    fn purge(
        &mut self,
        replica: usize,
        range: usize,
        publication: usize,
    ) -> Result<(), TestCaseError> {
        let publication = publication % self.publications.len();
        let (range, covered) = match range {
            0 => (PurgeRange::All, Covered::All),
            1 => {
                let introduced = self.publications[publication].1.clone();
                let range = PurgeRange::Publication(manifest(DIGITS[publication]));
                (range, Covered::Versions(introduced))
            }
            other => {
                let name = TABLES[other - 2];
                (table(name), Covered::Table(name.to_owned()))
            }
        };
        let purged = self.world.replicas[replica].purge(&range);
        if purged.is_ok() {
            self.event(Some(replica), covered);
        } else {
            prop_assert_eq!(self.world.replicas[replica].cache.entries(), 0);
        }
        Ok(())
    }

    /// Asks `query` of `publication` at `replica`.
    fn ask(
        &mut self,
        replica: usize,
        query: usize,
        publication: usize,
    ) -> Result<(), TestCaseError> {
        let versions = &self.publications[publication % self.publications.len()].0;
        let read = QUERIES[query].iter().map(|table| versions[*table].clone());
        let reads = ReadVersions {
            known: read.collect(),
            complete: true,
        };
        // The key covers the versions of what the plan reads.
        let name = format!("{query} {:?}", reads.known.as_slice());
        let cache = Arc::clone(&self.world.replicas[replica].cache);
        if let Some(found) = self.runtime.block_on(cache.find(&key(&name))) {
            self.hits += 1;
            return self.check(replica, found.facts.rows, &reads.known);
        }
        let mut running = self.running[replica].iter().rev();
        if let Some(running) = running.find(|running| running.name == name)
            && cache.may_share(&reads, running.mark)
        {
            self.shared += 1;
            return self.check(replica, running.began, &reads.known);
        }
        let mark = cache.mark();
        let mut gathering = cache.gather(&key(&name), reads.stored().cloned());
        gathering.add(&batch(0, 1), 8).unwrap();
        self.running[replica].push(Execution {
            name,
            reads,
            mark,
            began: self.now,
            gathering,
        });
        Ok(())
    }

    /// Checks that `replica` may give now an answer of `versions` whose execution began at the
    /// step `began`.
    fn check(
        &self,
        replica: usize,
        began: u64,
        versions: &DataVersions,
    ) -> Result<(), TestCaseError> {
        let now = self.clocks[0].now_monotonic();
        let covering = self
            .events
            .iter()
            .filter(|event| event.covered.has(versions));
        for event in covering.filter(|event| began < event.step) {
            let age = now.duration_since(event.at);
            let (by, step) = (event.purged_by, event.step);
            prop_assert!(
                by != Some(replica),
                "{} given after the purge {}",
                began,
                step
            );
            let limit = INTERVAL * 2;
            let in_time = if by.is_some() {
                age <= limit
            } else {
                age < limit
            };
            prop_assert!(in_time, "{} given {:?} after {}", began, age, step);
        }
        Ok(())
    }

    fn restart(&mut self, replica: usize) {
        let clock = Arc::clone(&self.clocks[replica]);
        let started = self.world.start(clock);
        self.world.replicas[replica] = started;
        self.running[replica].clear();
    }

    fn work(&mut self, work: &Work) {
        let store = self.world.store();
        match *work {
            Work::Settle => self.runtime.block_on(settle()),
            Work::Empty => store.empty(),
            Work::PutBack => {
                for (name, bytes) in &self.objects {
                    store.put(name, bytes.clone());
                }
            }
            Work::Fails(down) => store.behave(Behavior {
                down,
                ..Behavior::default()
            }),
            Work::RefusesRemovals(refuses) => store.refuse_removals(refuses),
        }
        for name in store.names() {
            let bytes = store.get(&name).unwrap();
            self.objects.entry(name).or_insert(bytes);
        }
    }

    fn take(&mut self, step: &Step) -> Result<(), TestCaseError> {
        self.now += 1;
        match *step {
            Step::Publish { changed } => self.publish(changed),
            Step::Withdraw { publication } => self.withdraw(publication),
            Step::Purge {
                replica,
                range,
                publication,
            } => self.purge(replica, range, publication)?,
            Step::Ask {
                replica,
                query,
                publication,
            } => self.ask(replica, query, publication)?,
            Step::End { replica } => {
                if !self.running[replica].is_empty() {
                    let ended = self.running[replica].remove(0);
                    // The rows of the result say when its execution began.
                    let _running = self.runtime.enter();
                    ended.gathering.finish(facts(ended.began));
                    prop_assert!(ended.reads.complete);
                }
            }
            Step::Pass { seconds } => {
                for clock in &self.clocks {
                    clock.advance(Duration::from_secs(seconds));
                }
            }
            Step::Refresh { replica } => drop(self.world.replicas[replica].refresh()),
            Step::Restart { replica } => self.restart(replica),
            Step::DurableFails { replica, fails } => {
                let durable = &self.world.replicas[replica].durable_fails;
                durable.store(fails, Ordering::SeqCst);
            }
            Step::CatalogFails { manifests, fails } => {
                let catalog = &self.world.catalog;
                let failing = if manifests {
                    &catalog.manifests_fail
                } else {
                    &catalog.fails
                };
                failing.store(fails, Ordering::SeqCst);
            }
            Step::Work(ref work) => self.work(work),
        }
        Ok(())
    }
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(512))]

    #[test]
    fn cch_7_4b_nothing_computed_before_a_purge_or_a_withdrawal_comes_back(
        steps in prop::collection::vec(step(), 1..250)
    ) {
        let mut model = Model::new(World::of(3));
        for step in &steps {
            model.take(step)?;
        }
    }

    // Covers: behavior/cache.md#36, behavior/cache.md#44
    #[test]
    fn cch_7_4_nothing_covered_comes_back_through_the_shared_tier(
        steps in prop::collection::vec(sharing_step(), 1..250)
    ) {
        let _listening = tracing::subscriber::set_default(Events::default());
        let mut model = Model::new(World::sharing(3));
        for step in &steps {
            model.take(step)?;
        }
    }
}

/// The steps of the test above do use the cache and do share executions, before and after a
/// purge.
#[test]
fn cch_1_1_the_model_of_the_replicas_gives_stored_and_shared_answers() {
    let mut model = Model::new(World::of(3));
    let ask = Step::Ask {
        replica: 0,
        query: 2,
        publication: 0,
    };
    let end = Step::End { replica: 0 };
    let purge = Step::Purge {
        replica: 0,
        range: 2,
        publication: 0,
    };
    for step in [&ask, &ask, &end, &ask, &purge, &ask, &ask, &end, &ask] {
        model.take(step).unwrap();
    }
    assert_eq!((model.hits, model.shared), (2, 2));

    assert_eq!(model.world.durable.keys().len(), 1);
}

/// The steps over the shared tier do give what another replica computed, until it is purged.
#[test]
fn cch_3_3_the_model_of_the_replicas_gives_what_another_computed() {
    let mut model = Model::new(World::sharing(3));
    let ask = |replica| Step::Ask {
        replica,
        query: 2,
        publication: 0,
    };
    let purge = Step::Purge {
        replica: 2,
        range: 2,
        publication: 0,
    };
    let settle = || Step::Work(Work::Settle);
    for step in [ask(0), Step::End { replica: 0 }, settle(), ask(1), ask(2)] {
        model.take(&step).unwrap();
    }
    assert_eq!(model.hits, 2);
    assert_eq!(model.objects.len(), 1);
    for step in [
        purge,
        ask(2),
        settle(),
        Step::Work(Work::PutBack),
        Step::Restart { replica: 1 },
        Step::Refresh { replica: 1 },
        ask(1),
        ask(2),
    ] {
        model.take(&step).unwrap();
    }
    assert_eq!((model.hits, model.shared), (2, 1));
}
