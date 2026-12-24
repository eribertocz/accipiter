//! The passes that keep the size of the shared tier (CCH-5.4 to CCH-5.5).
//!
//! In each period, the replica that writes the claim lists the tier, removes what exceeds its cap
//! and writes what remains. The others wait for that result, and then set again the bytes they
//! count for the work place, which the pass lowered (CCH-5.4b).

use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use accipiter_ports::{StoreError, UtcTimestamp, parse_instant};
use serde_json::{Value, json};
use tokio::task::JoinSet;

use super::eviction::{Plan, Removal, Total, plan};
use super::{SharedTier, name};
use crate::metrics::{self, Evicted, Tier};

/// How often a pass is made, 10 minutes **[Default]**.
const PERIOD: Duration = Duration::from_mins(10);

/// How long a replica waits to look again for what another one does.
const LOOK_AGAIN: Duration = Duration::from_secs(30);

/// How long a replica waits for the result of the pass of another before it counts the work place
/// without it.
const RESULT_LATE: Duration = Duration::from_mins(5);

/// The entries removed at once.
const REMOVALS_AT_ONCE: usize = 8;

/// The most bytes of the result of a pass.
const MAX_RESULT: u64 = 1024;

/// What a pass left in the shared tier.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TierCount {
    /// The entries.
    pub entries: u64,
    /// The bytes of their objects.
    pub bytes: u64,
    /// When they were counted, by the clock of the replica that did.
    pub counted_at: UtcTimestamp,
}

/// The passes as this replica knows them.
#[derive(Debug, Default)]
pub(super) struct Passes {
    count: Mutex<Option<TierCount>>,
    progress: tokio::sync::Mutex<Progress>,
}

/// What this replica did in a period.
#[derive(Debug, Default)]
struct Progress {
    /// The number of the period, counted from the epoch.
    period: Option<i128>,
    step: Step,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
enum Step {
    /// Nobody is known to have claimed the pass.
    #[default]
    Unclaimed,
    /// This replica claimed the pass and has not made it yet.
    Claimed,
    /// This replica made it, and has not stated yet that this remains.
    Made(TierCount),
    /// Another replica makes it.
    Waiting,
    /// As [`Step::Waiting`], and the work place was counted without its result.
    Counted,
    /// Nothing else to do in the period.
    Ended,
}

impl Passes {
    /// What the newest pass known left.
    pub(super) fn count(&self) -> Option<TierCount> {
        *self.count.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn note(&self, count: TierCount) {
        let newest = {
            let mut known = self.count.lock().unwrap_or_else(PoisonError::into_inner);
            let newest = known.is_none_or(|known| known.counted_at <= count.counted_at);
            if newest {
                *known = Some(count);
            }
            newest
        };
        if newest {
            metrics::size(Tier::Shared, count.entries, count.bytes);
        }
    }
}

/// The period of `now`: its number and its start.
fn period_of(now: UtcTimestamp) -> (i128, UtcTimestamp) {
    let number = now.unix_nanoseconds().div_euclid(nanoseconds(PERIOD));
    let start = number * nanoseconds(PERIOD);
    (number, UtcTimestamp::from_unix_nanoseconds(start))
}

fn nanoseconds(duration: Duration) -> i128 {
    i128::try_from(duration.as_nanos()).unwrap_or(i128::MAX)
}

/// The start of a period as the name of a folder in every file system: its RFC 3339 text without
/// separators nor fraction, `20261128T061000Z`.
fn folder_name(start: UtcTimestamp) -> String {
    let text = start.rfc3339_microseconds();
    let seconds = text.split('.').next().unwrap_or(&text);
    let digits = seconds
        .chars()
        .filter(|character| !"-:".contains(*character));
    digits.chain(std::iter::once('Z')).collect()
}

impl SharedTier {
    /// Makes the passes of this replica, one after another, until it is dropped.
    pub async fn keep_size(self: Arc<Self>) {
        loop {
            let wait = self.pass().await;
            tokio::time::sleep(wait).await;
        }
    }

    /// Does what this replica has to do now for the pass of the period in course, and gives how
    /// long to wait before calling it again.
    pub async fn pass(&self) -> Duration {
        let mut progress = self.passes.progress.lock().await;
        let now = self.clock.now_utc();
        let (number, start) = period_of(now);
        if progress.period != Some(number) {
            *progress = Progress {
                period: Some(number),
                step: Step::Unclaimed,
            };
        }
        // What fails is tried again until the period ends, from the step where it was.
        if self.advance(&mut progress.step, start, now).await.is_err() {
            metrics::shared_failure();
        }
        let now = self.clock.now_utc();
        let left = nanoseconds(PERIOD) - (now.unix_nanoseconds() - start.unix_nanoseconds());
        let left = u64::try_from(left).map_or(Duration::ZERO, Duration::from_nanos);
        if progress.step == Step::Ended {
            left
        } else {
            left.min(LOOK_AGAIN)
        }
    }

    /// Goes on from `step` in the period that began at `start`, and leaves there how far it went.
    async fn advance(
        &self,
        step: &mut Step,
        start: UtcTimestamp,
        now: UtcTimestamp,
    ) -> Result<(), StoreError> {
        let folder = folder_name(start);
        if *step == Step::Unclaimed
            && let Some(claim) = name::of_pass(&folder, "claim")
            && self.store.create(&claim, Vec::new()).await?
        {
            *step = Step::Claimed;
        }
        if *step == Step::Claimed {
            *step = Step::Made(self.keep_cap(start, now).await?);
        }
        match *step {
            Step::Ended => {}
            Step::Made(count) => {
                if let Some(name) = name::of_pass(&folder, "result") {
                    self.store.create(&name, result_text(count)).await?;
                }
                *step = Step::Ended;
            }
            Step::Unclaimed | Step::Claimed | Step::Waiting | Step::Counted => {
                *step = self.follow(*step, start, now).await?;
            }
        }
        Ok(())
    }

    /// The step after `step` of a replica that waits for the pass of another.
    async fn follow(
        &self,
        step: Step,
        start: UtcTimestamp,
        now: UtcTimestamp,
    ) -> Result<Step, StoreError> {
        if self.passes.count().is_none() {
            let before = start.unix_nanoseconds() - nanoseconds(PERIOD);
            let before = UtcTimestamp::from_unix_nanoseconds(before);
            self.note_result(&folder_name(before)).await?;
        }
        let ended = self.note_result(&folder_name(start)).await?;
        let late = now.unix_nanoseconds() - start.unix_nanoseconds() >= nanoseconds(RESULT_LATE);
        if ended || (late && step != Step::Counted) {
            self.store.recount(&[]).await?;
        }
        Ok(match (ended, late) {
            (true, _) => Step::Ended,
            (false, true) => Step::Counted,
            (false, false) => Step::Waiting,
        })
    }

    /// Takes note of the result of the pass `folder`; whether there is one.
    async fn note_result(&self, folder: &str) -> Result<bool, StoreError> {
        let Some(name) = name::of_pass(folder, "result") else {
            return Ok(false);
        };
        let Some(mut opened) = self.store.open(&name).await? else {
            return Ok(false);
        };
        let mut text = Vec::new();
        if opened.size <= MAX_RESULT {
            while let Some(part) = opened.content.next_part().await? {
                text.extend(part);
            }
        }
        if let Some(count) = parse_result(&text) {
            self.passes.note(count);
        }
        Ok(true)
    }

    /// Makes the pass of the period that began at `start`: lists, removes, and gives what remains
    /// (CCH-5.4).
    async fn keep_cap(
        &self,
        start: UtcTimestamp,
        now: UtcTimestamp,
    ) -> Result<TierCount, StoreError> {
        let folders = name::entries().zip(name::passes());
        let (entries, passes) = folders.ok_or(StoreError::Unavailable)?;
        let listed = self.store.recount(&[entries, passes.clone()]).await?;
        let versions = self.engine_versions.iter();
        let own: Vec<String> = versions
            .map(|version| self.names.end_of_folder(version))
            .collect();
        let settings = self.settings;
        // Many entries take time to sort, which no request has to wait for.
        let plan = move || plan(listed, &passes, &own, &settings, now);
        let plan = tokio::task::spawn_blocking(plan).await;
        let plan = plan.map_err(|_| StoreError::Unavailable)?;
        let total = self.remove_all(plan, start).await;
        let count = TierCount {
            entries: total.entries,
            bytes: total.bytes,
            counted_at: now,
        };
        self.passes.note(count);
        Ok(count)
    }

    /// Removes what `plan` says, some at once, until the period that began at `start` ends or the
    /// store fails; what the tier holds then. What is left is for the next pass.
    async fn remove_all(&self, plan: Plan, start: UtcTimestamp) -> Total {
        let Plan {
            mut total,
            removals,
        } = plan;
        let mut evicted = [0_u64; 2];
        let mut removals = removals.into_iter();
        let mut removing = JoinSet::new();
        let mut going = true;
        loop {
            going &= period_of(self.clock.now_utc()).1 == start;
            while going && removing.len() < REMOVALS_AT_ONCE {
                let Some(removal) = removals.next() else {
                    break;
                };
                let store = Arc::clone(&self.store);
                removing.spawn(async move {
                    let removed = store.remove(&removal.key, removal.size).await;
                    removed.map(|()| removal)
                });
            }
            let Some(removed) = removing.join_next().await else {
                break;
            };
            match removed {
                Ok(Ok(Removal {
                    size,
                    reason: Some(reason),
                    ..
                })) => {
                    total.remove(size);
                    let [space, version] = &mut evicted;
                    *(if reason == Evicted::Space {
                        space
                    } else {
                        version
                    }) += 1;
                }
                Ok(Ok(_)) => {}
                Ok(Err(_)) | Err(_) => {
                    metrics::shared_failure();
                    going = false;
                }
            }
        }
        let [space, version] = evicted;
        metrics::evicted(Tier::Shared, Evicted::Space, space);
        metrics::evicted(Tier::Shared, Evicted::Version, version);
        total
    }
}

/// The result of a pass, as it is written.
fn result_text(count: TierCount) -> Vec<u8> {
    let document = json!({
        "bytes": count.bytes,
        "counted_at": count.counted_at.rfc3339_microseconds(),
        "entries": count.entries,
    });
    document.to_string().into_bytes()
}

/// The result that `text` states, or `None` when it is not one.
fn parse_result(text: &[u8]) -> Option<TierCount> {
    let document: Value = serde_json::from_slice(text).ok()?;
    Some(TierCount {
        entries: document.get("entries")?.as_u64()?,
        bytes: document.get("bytes")?.as_u64()?,
        counted_at: parse_instant(document.get("counted_at")?.as_str()?)?,
    })
}
