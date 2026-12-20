//! The wait of the audit log: how long a group fills and how long a request waits for its record
//! (AUD-6.3, AUD-6.6).
//!
//! `accipiter-audit` waits only through [`AuditWait`], so its tests drive the time with a test
//! implementation and never with real time (CFS-3.11, ENG-4.2). [`SystemWait`] is the runtime
//! implementation.

mod system;

use std::time::Duration;

pub use system::SystemWait;

use crate::PortFuture;

/// A source of waits.
pub trait AuditWait: Send + Sync {
    /// Completes once `duration` has passed. A zero `duration` completes at once.
    fn wait(&self, duration: Duration) -> PortFuture<'_, ()>;
}
