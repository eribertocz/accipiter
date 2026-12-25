//! The users that load a replica without a pause while a part of it is interrupted.

use std::collections::BTreeMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::Duration;

use super::{Outcome, PATIENCE, Site, outcome, until};
use crate::common::served::Stopwatch;

/// The users, each with a request in progress at every moment: more than the worker processes.
const USERS: u32 = 6;

/// The questions of each user are its own, so that no two requests run once for both.
const QUESTIONS_OF_A_USER: u32 = 1_000_000;

/// The load of one replica.
pub struct Load {
    outcomes: Arc<Mutex<BTreeMap<Outcome, usize>>>,
    ended: Arc<AtomicBool>,
    users: Vec<JoinHandle<()>>,
}

impl Load {
    /// Starts the load of the replica of `site`, and waits until each user could have an answer.
    pub fn start(site: &Site) -> Self {
        let outcomes = Arc::new(Mutex::new(BTreeMap::new()));
        let ended = Arc::new(AtomicBool::new(false));
        let address = site.installation.address;
        let users = (0..USERS)
            .map(|user| {
                let token = site.token(&format!("user-{user}"), &["accipiter:query"]);
                let (outcomes, ended) = (Arc::clone(&outcomes), Arc::clone(&ended));
                std::thread::spawn(move || {
                    for number in user * QUESTIONS_OF_A_USER.. {
                        if ended.load(Ordering::SeqCst) {
                            return;
                        }
                        let outcome = outcome(address, &token, number);
                        *outcomes.lock().unwrap().entry(outcome).or_default() += 1;
                    }
                })
            })
            .collect();
        let load = Self {
            outcomes,
            ended,
            users,
        };
        load.until_served();
        load
    }

    /// Forgets the outcomes so far, and those of the requests in progress now.
    pub fn forget(&self) {
        self.take();
        until("each request in progress ends", || {
            self.outcomes.lock().unwrap().values().sum::<usize>() >= USERS as usize * 2
        });
        self.take();
    }

    /// The outcomes since the last call, each with how many there were.
    pub fn take(&self) -> BTreeMap<Outcome, usize> {
        std::mem::take(&mut self.outcomes.lock().unwrap())
    }

    /// Waits until a request has the outcome `wanted`, and returns the outcomes since the last
    /// call.
    pub fn until(&self, wanted: &Outcome) -> BTreeMap<Outcome, usize> {
        let since = Stopwatch::start();
        while !self.outcomes.lock().unwrap().contains_key(wanted) {
            let outcomes = self.outcomes.lock().unwrap().clone();
            assert!(since.elapsed() < PATIENCE, "no {wanted:?}: {outcomes:?}");
            std::thread::sleep(Duration::from_millis(50));
        }
        self.take()
    }

    /// Waits until requests are served, and only that: every outcome of a while is
    /// [`Outcome::Served`].
    pub fn until_served(&self) {
        until("every request is served", || {
            self.forget();
            until("requests end", || {
                self.outcomes.lock().unwrap().values().sum::<usize>() >= USERS as usize
            });
            self.take().into_keys().eq([Outcome::Served])
        });
    }

    /// Ends the load. Every request in progress has its answer.
    pub fn end(mut self) {
        self.ended.store(true, Ordering::SeqCst);
        for user in std::mem::take(&mut self.users) {
            user.join().expect("no answer is wrong");
        }
    }
}

impl Drop for Load {
    fn drop(&mut self) {
        self.ended.store(true, Ordering::SeqCst);
    }
}
