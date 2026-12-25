//! The limits component of the replica, and what it tells: the metrics of the lanes, the queues and
//! the circuit breakers (OPS-5.4), and the records and the alarm of a circuit breaker that opens
//! or closes (LIM-9.6).

use std::num::NonZeroU64;
use std::sync::Arc;
use std::time::Duration;

use accipiter_core::Clock;
use accipiter_limits::{DailyQuota, Limits, LimitsSettings};
use accipiter_ports::{AlarmEvent, AuditEvent, AuditTrail, CircuitChange, Lane, LimitsMonitor};
use tokio::sync::mpsc::{UnboundedReceiver, UnboundedSender, unbounded_channel};
use tokio::task::JoinHandle;
use tokio::time::timeout;

use crate::telemetry::metrics::{LimitsMetrics, SOURCE_CIRCUIT_OPEN};

/// The time the changes told before the stop have to be recorded.
const RECORDED: Duration = Duration::from_millis(500);

/// The task that records the changes of the circuit breakers.
pub struct CircuitRecords {
    changes: UnboundedSender<Told>,
    recording: JoinHandle<()>,
}

impl CircuitRecords {
    /// Records the changes told so far, for at most half a second, and no other.
    pub async fn stop(self) {
        if self.changes.send(Told::Stop).is_ok() {
            let _ = timeout(RECORDED, self.recording).await;
        }
    }
}

/// What the monitor tells the task that records.
enum Told {
    /// A circuit breaker opened or closed.
    Changed(CircuitChange),
    /// The replica stops: nothing comes after.
    Stop,
}

/// How the replicas share the limits of a user (LIM-4.4a, LIM-4.5).
pub(super) struct SharedLimits {
    /// The replicas expected, each with its share; one when none is declared.
    pub replicas: Option<NonZeroU64>,
    /// The daily quota, counted by all of them.
    pub quota: Arc<DailyQuota>,
}

/// The limits component of `settings`, shared as `shared` says, and the task that records in `audit` each circuit breaker
/// that opens or closes, in order, until it is stopped.
pub(super) fn limits(
    settings: &LimitsSettings,
    shared: SharedLimits,
    clock: &Arc<dyn Clock>,
    audit: Arc<dyn AuditTrail>,
) -> (Arc<Limits>, CircuitRecords) {
    let (changes, received) = unbounded_channel();
    let records = CircuitRecords {
        changes: changes.clone(),
        recording: tokio::spawn(record_changes(received, audit)),
    };
    let monitor = Arc::new(ReplicaLimits { changes });
    let limits = Limits::new(settings, Arc::clone(clock), monitor)
        .with_replicas(shared.replicas.unwrap_or(NonZeroU64::MIN))
        .with_quota(shared.quota);
    (Arc::new(limits), records)
}

/// Tells the metrics at once, and leaves each change of a circuit breaker to the task that records
/// it: no request waits for the audit log (LIM-9.6).
struct ReplicaLimits {
    changes: UnboundedSender<Told>,
}

impl LimitsMonitor for ReplicaLimits {
    fn occupancy(&self, lane: &Lane, busy: u64, queued: u64) {
        LimitsMetrics.occupancy(lane, busy, queued);
    }

    fn waited(&self, lane: &Lane, wait: Duration) {
        LimitsMetrics.waited(lane, wait);
    }

    fn circuit(&self, change: &CircuitChange) {
        LimitsMetrics.circuit(change);
        // The task that receives lasts until the replica stops, after its requests.
        let _ = self.changes.send(Told::Changed(change.clone()));
    }

    fn declared(&self, source: &str) {
        LimitsMetrics.declared(source);
    }
}

/// Records each change of `received` in `audit`, then what happens to its alarm. A record that is
/// not confirmed stops nothing: the circuit breaker is already open or closed.
async fn record_changes(mut received: UnboundedReceiver<Told>, audit: Arc<dyn AuditTrail>) {
    while let Some(Told::Changed(change)) = received.recv().await {
        let alarm = change.alarm.map(|change| {
            AuditEvent::Alarm(AlarmEvent {
                alarm_type: SOURCE_CIRCUIT_OPEN,
                change,
            })
        });
        let circuit = AuditEvent::SourceCircuit {
            source: change.source,
            opened: change.opened,
        };
        for event in std::iter::once(circuit).chain(alarm) {
            let _recorded = audit.record(&event).await;
        }
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Mutex;

    use accipiter_ports::{AlarmChange, AuditError, PortFuture, RecordPosition};

    use super::*;

    /// An audit log that confirms nothing and keeps what it was asked to record.
    #[derive(Default)]
    struct Down(Mutex<Vec<String>>);

    impl AuditTrail for Down {
        fn record<'a>(
            &'a self,
            event: &'a AuditEvent,
        ) -> PortFuture<'a, Result<RecordPosition, AuditError>> {
            let told = match event {
                AuditEvent::SourceCircuit { source, opened } => format!("{source} {opened}"),
                AuditEvent::Alarm(alarm) => format!("{} {:?}", alarm.alarm_type, alarm.change),
                _ => "another".to_owned(),
            };
            self.0.lock().unwrap().push(told);
            Box::pin(std::future::ready(Err(AuditError::Unavailable)))
        }
    }

    // Covers: behavior/limits/circuit-breaker.md#8
    #[test]
    fn lim_9_6_a_circuit_breaker_that_opens_and_closes_is_recorded_with_its_alarm() {
        let audit = Arc::new(Down::default());
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_time()
            .build()
            .unwrap();
        runtime.block_on(async {
            let (changes, received) = unbounded_channel();
            let monitor = ReplicaLimits {
                changes: changes.clone(),
            };
            let recording = tokio::spawn(record_changes(received, Arc::clone(&audit) as _));
            let change = |opened, alarm| CircuitChange {
                source: "gold".to_owned(),
                opened,
                alarm: Some(alarm),
            };
            monitor.circuit(&change(true, AlarmChange::Opened));
            monitor.circuit(&change(false, AlarmChange::Closed));
            // The stop waits for what was told, while the monitor still lives.
            CircuitRecords { changes, recording }.stop().await;
        });
        assert_eq!(
            *audit.0.lock().unwrap(),
            [
                "gold true",
                "source_circuit_open Opened",
                "gold false",
                "source_circuit_open Closed",
            ]
        );
    }
}
