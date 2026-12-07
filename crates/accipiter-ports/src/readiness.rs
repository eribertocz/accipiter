//! A dependency whose availability `/readyz` reports (API-9.2).

use crate::PortFuture;

/// A dependency of the replica that the background check of readiness asks: the audit log, the
/// signing keys, the durable storage or the worker processes (API-9.2).
///
/// Only the background check calls it, never a request (API-9.2).
pub trait ReadinessProbe: Send + Sync {
    /// Whether the dependency is available now.
    ///
    /// # Errors
    ///
    /// None: a dependency that cannot answer is not available.
    fn is_available(&self) -> PortFuture<'_, bool>;
}
