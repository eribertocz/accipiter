//! The orderly stop of `serve` (ADM-10.3): the signals that ask for it, and its steps. The doors
//! refuse new connections and answer the requests in progress for at most [`GRACE`], while the jobs
//! that run return to the queue (JOB-2.3a); the rest
//! is cancelled and records its end; the worker processes end; then the audit log writes the
//! final record of its chain and the last seal (AUD-6.4), and the usage and the quotas counted
//! today are written (DIS-4.4a, LIM-4.4a). Each step has its own limit, so that
//! one that does not end leaves time for the seal and the whole stop takes at most 30 seconds.

use std::future::{Future, poll_fn};
use std::pin::pin;
use std::sync::Arc;
use std::task::Poll;
use std::time::Duration;

use accipiter_core::QueryPath;
use accipiter_door_api::ApiDoor;
use accipiter_door_mcp::McpDoor;
use accipiter_executor_duckdb::PoolExecutor;
use tokio::sync::oneshot;
use tokio::time::timeout;

use super::ServeFailure;
use super::data::ReplicaSealer;
use super::limits::CircuitRecords;
use super::quota::ReplicaQuota;
use super::usage::ReplicaUsage;

/// The time the requests in progress have to be answered (ADM-10.3).
const GRACE: Duration = Duration::from_secs(20);

/// The time everything after the requests may take.
const CLOSING: Duration = Duration::from_secs(8);

/// The time the cancelled requests have to record their end while their worker processes confirm.
const CANCELLED: Duration = Duration::from_secs(3);

/// The time the worker processes have to end.
const WORKERS: Duration = Duration::from_secs(2);

/// The time the requests of the worker processes that were ended have to record their end.
const ENDED: Duration = Duration::from_secs(1);

/// The time from the signal within which the last export of the telemetry ends: the whole stop
/// takes at most 30 seconds.
pub const TOTAL: Duration = Duration::from_secs(29);

/// The signals that stop `serve`: SIGTERM and SIGINT on Linux and macOS, `CTRL_BREAK_EVENT` and
/// `CTRL_C_EVENT` on Windows (ADM-10.3). While it is kept, a further signal changes nothing.
pub struct StopSignals {
    #[cfg(unix)]
    first: tokio::signal::unix::Signal,
    #[cfg(unix)]
    second: tokio::signal::unix::Signal,
    #[cfg(windows)]
    first: tokio::signal::windows::CtrlBreak,
    #[cfg(windows)]
    second: tokio::signal::windows::CtrlC,
}

impl StopSignals {
    /// Listens for the signals from now, within a runtime.
    ///
    /// # Errors
    ///
    /// [`ServeFailure::Signal`] when a handler cannot be installed.
    #[cfg(unix)]
    pub fn listen() -> Result<Self, ServeFailure> {
        use tokio::signal::unix::{SignalKind, signal};
        let listen = |kind| signal(kind).map_err(|_| ServeFailure::Signal);
        Ok(Self {
            first: listen(SignalKind::terminate())?,
            second: listen(SignalKind::interrupt())?,
        })
    }

    /// Listens for the signals from now, within a runtime.
    ///
    /// # Errors
    ///
    /// [`ServeFailure::Signal`] when a handler cannot be installed.
    #[cfg(windows)]
    pub fn listen() -> Result<Self, ServeFailure> {
        use tokio::signal::windows::{ctrl_break, ctrl_c};
        Ok(Self {
            first: ctrl_break().map_err(|_| ServeFailure::Signal)?,
            second: ctrl_c().map_err(|_| ServeFailure::Signal)?,
        })
    }

    /// Ends once one of the signals arrived.
    pub async fn received(&mut self) {
        poll_fn(|context| {
            if self.first.poll_recv(context).is_ready() || self.second.poll_recv(context).is_ready()
            {
                Poll::Ready(())
            } else {
                Poll::Pending
            }
        })
        .await;
    }
}

/// A started replica: its doors, `None` when turned off (API-1.4), and what its stop closes.
pub struct Serving {
    /// The API door.
    pub door: Option<ApiDoor>,
    /// The MCP door, when it is turned on (MCP-1.5).
    pub mcp: Option<McpDoor>,
    /// The data request path, whose requests in progress record their end.
    pub path: Arc<QueryPath>,
    /// The executors over the worker processes, one for each lane.
    pub workers: Vec<Arc<PoolExecutor>>,
    /// The records of the circuit breakers, written before the audit log closes (LIM-9.6).
    pub circuits: CircuitRecords,
    /// The sealer of the audit log.
    pub sealer: Arc<ReplicaSealer>,
    /// The usage of the metrics and fields (DIS-4.4a).
    pub usage: Arc<ReplicaUsage>,
    /// The daily quota (LIM-4.4a).
    pub quota: Arc<ReplicaQuota>,
}

impl Serving {
    /// Serves until `stop` ends, then stops in order (ADM-10.3). Turned off, nothing listens and
    /// only `stop` is awaited (API-1.4).
    pub async fn until(self, stop: impl Future<Output = ()>) {
        let Self {
            door,
            mcp,
            path,
            workers,
            circuits,
            sealer,
            usage,
            quota,
        } = self;
        let (stopped, stops) = oneshot::channel::<()>();
        let jobs = Arc::clone(&path);
        let returned = tokio::spawn(async move {
            let _ = stops.await;
            jobs.stop_jobs().await;
        });
        let stop = async {
            stop.await;
            drop(stopped);
        };
        serve_doors(door, mcp, stop).await;
        let closed = async {
            let ended = async {
                let _ = returned.await;
                path.deliveries_ended().await;
            };
            let _ = timeout(CANCELLED, ended).await;
            if !workers.is_empty() {
                // Every lane at the same time, within the same limit.
                let stop =
                    |lane: Arc<PoolExecutor>| tokio::task::spawn_blocking(move || lane.stop());
                let stopping: Vec<_> = workers.into_iter().map(stop).collect();
                let stopped = async {
                    for lane in stopping {
                        let _ = lane.await;
                    }
                };
                let _ = timeout(WORKERS, stopped).await;
                let _ = timeout(ENDED, path.deliveries_ended()).await;
            }
            circuits.stop().await;
            // At the same time as the last seal, which they never delay.
            let counted = tokio::spawn(async move { usage.stop().await });
            let consumed = tokio::spawn(async move { quota.write().await });
            let _ = sealer.shutdown().await;
            let _ = counted.await;
            let _ = consumed.await;
        };
        let _ = timeout(CLOSING, closed).await;
    }
}

/// Serves the doors `api` and `mcp` until `stop` ends, then closes both at the same time, each
/// within [`GRACE`] (ADM-10.3).
async fn serve_doors(api: Option<ApiDoor>, mcp: Option<McpDoor>, stop: impl Future<Output = ()>) {
    let (asked, asks) = oneshot::channel::<()>();
    let mcp = mcp.map(|mcp| {
        let asked = async {
            let _ = asks.await;
        };
        tokio::spawn(mcp.serve_until(asked, GRACE))
    });
    let stop = async {
        stop.await;
        drop(asked);
    };
    match api {
        Some(api) => api.serve_until(stop, GRACE).await,
        None => stop.await,
    }
    if let Some(mcp) = mcp {
        let _ = mcp.await;
    }
}

/// Runs the replica that `starting` starts until `stopping` ends, calling `started` once it
/// serves. A stop asked while it starts waits for the start for at most [`GRACE`], so that an
/// audit log already open is closed in order.
///
/// # Errors
///
/// The failure of `starting`.
pub async fn run_replica(
    starting: impl Future<Output = Result<Serving, ServeFailure>>,
    stopping: impl Future<Output = ()>,
    started: impl FnOnce(),
) -> Result<(), ServeFailure> {
    let mut starting = pin!(starting);
    let mut stopping = pin!(stopping);
    let first = poll_fn(|context| {
        if let Poll::Ready(serving) = starting.as_mut().poll(context) {
            return Poll::Ready(Some(serving));
        }
        stopping.as_mut().poll(context).map(|()| None)
    })
    .await;
    if let Some(serving) = first {
        let serving = serving?;
        started();
        serving.until(stopping).await;
    } else if let Ok(serving) = timeout(GRACE, starting).await {
        serving?.until(std::future::ready(())).await;
    }
    Ok(())
}
