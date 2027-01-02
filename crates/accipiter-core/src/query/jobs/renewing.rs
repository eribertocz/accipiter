//! The renewal of the state of a job while this replica runs it (JOB-2.3a).

use std::sync::Arc;

use accipiter_contracts::codes::ErrorCode;
use accipiter_ports::CancelledBy;
use tokio::sync::oneshot;
use tokio::task::JoinHandle;

use super::super::withdrawal::Withdrawal;
use super::Jobs;
use super::claim::{Claim, NotWritten};

/// Renews the state of a job while it runs, and cancels its execution when this replica lost it
/// or stops (JOB-2.3a), or the client that waits for it goes away, until it is dropped.
pub(super) struct Renewing(JoinHandle<()>);

impl Renewing {
    pub(super) fn start(
        claim: Arc<Claim>,
        jobs: &Arc<Jobs>,
        stopper: Withdrawal,
        left: Option<oneshot::Receiver<()>>,
    ) -> Self {
        let every = jobs.settings.times.renew;
        let mut stopping = jobs.stopping.subscribe();
        Self(tokio::spawn(async move {
            let left = async {
                match left {
                    Some(left) => drop(left.await),
                    None => std::future::pending().await,
                }
            };
            tokio::pin!(left);
            loop {
                tokio::select! {
                    () = tokio::time::sleep(every) => {
                        if claim.renew().await == Err(NotWritten::Lost) {
                            break;
                        }
                    }
                    () = &mut left => return stopper.withdraw(CancelledBy::Client),
                    () = async { drop(stopping.wait_for(|stopping| *stopping).await) } => break,
                }
            }
            stopper.fail(ErrorCode::JobInterrupted);
        }))
    }
}

impl Drop for Renewing {
    fn drop(&mut self) {
        self.0.abort();
    }
}
