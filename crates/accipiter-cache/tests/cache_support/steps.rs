//! What happens to a few replicas in the test that nothing comes back: publications, withdrawals,
//! purges, questions, the passing of time and stores that fail.

use proptest::prelude::*;

/// The tables of the publications.
pub const TABLES: [&str; 3] = ["sales", "stock", "zones"];

/// What a query reads, as a set of tables: each query is of one or two of them.
pub const QUERIES: [&[usize]; 4] = [&[0], &[1], &[0, 2], &[1, 2]];

/// The digits that name the publications, in order.
pub const DIGITS: [char; 15] = [
    '1', '2', '3', '4', '5', '6', '7', '8', '9', 'a', 'b', 'c', 'd', 'e', 'f',
];

/// What happens to the replicas, one thing after the other.
#[derive(Debug, Clone)]
pub enum Step {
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
        /// How many publications before the last.
        back: usize,
    },
    /// Ends the oldest execution in progress of the replica, or the newest.
    End {
        replica: usize,
        newest: bool,
    },
    Pass {
        seconds: u64,
    },
    Refresh {
        replica: usize,
    },
    /// An interval passes, and every replica reads as it does then.
    Interval,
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
    /// A purge and something else at once, one step of one or of the other at a time.
    AtOnce {
        /// Of the replica, the range and the publication.
        purge: (usize, usize, usize),
        /// Whether the replica of the purge starts then, and has the marks to read.
        starts: bool,
        other: Other,
        order: Vec<bool>,
    },
}

/// What happens at the same time as a purge.
#[derive(Debug, Clone)]
pub enum Other {
    Purge(usize, usize, usize),
    Refresh(usize),
}

/// What happens to the work place, where the shared tier is.
#[derive(Debug, Clone)]
pub enum Work {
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
pub fn sharing_step() -> impl Strategy<Value = Step> {
    let work = prop_oneof![
        6 => Just(Work::Settle),
        1 => Just(Work::Empty),
        2 => Just(Work::PutBack),
        1 => any::<bool>().prop_map(Work::Fails),
        1 => any::<bool>().prop_map(Work::RefusesRemovals),
    ];
    prop_oneof![5 => step(), 2 => work.prop_map(Step::Work)]
}

/// The steps of replicas with the memory tier.
pub fn step() -> impl Strategy<Value = Step> {
    let replica = 0..3_usize;
    let publication = 0..DIGITS.len();
    let purge = (replica.clone(), 0..5_usize, publication.clone());
    let other = prop_oneof![
        purge.clone().prop_map(|(replica, range, publication)| {
            Other::Purge(replica, range, publication)
        }),
        replica.clone().prop_map(Other::Refresh),
    ];
    let order = prop::collection::vec(any::<bool>(), 1..12)
        .prop_filter("each makes a step", |order| {
            order.contains(&true) && order.contains(&false)
        });
    let at_once = (purge, prop::bool::weighted(0.3), other, order);
    prop_oneof![
        3 => at_once.prop_map(|(purge, starts, other, order)| {
            Step::AtOnce { purge, starts, other, order }
        }),
        3 => any::<[bool; 3]>().prop_map(|changed| Step::Publish { changed }),
        1 => publication.clone().prop_map(|publication| Step::Withdraw { publication }),
        3 => (replica.clone(), 0..5_usize, publication.clone())
            .prop_map(|(replica, range, publication)| Step::Purge { replica, range, publication }),
        24 => (replica.clone(), 0..QUERIES.len(), 0..3_usize)
            .prop_map(|(replica, query, back)| Step::Ask { replica, query, back }),
        8 => Just(Step::Interval),
        16 => (replica.clone(), any::<bool>())
            .prop_map(|(replica, newest)| Step::End { replica, newest }),
        3 => prop::sample::select(vec![1, 15, 29, 30, 31, 60])
            .prop_map(|seconds| Step::Pass { seconds }),
        6 => replica.clone().prop_map(|replica| Step::Refresh { replica }),
        1 => replica.clone().prop_map(|replica| Step::Restart { replica }),
        2 => (replica, prop::bool::weighted(0.15))
            .prop_map(|(replica, fails)| Step::DurableFails { replica, fails }),
        2 => (any::<bool>(), prop::bool::weighted(0.15))
            .prop_map(|(manifests, fails)| Step::CatalogFails { manifests, fails }),
    ]
}
