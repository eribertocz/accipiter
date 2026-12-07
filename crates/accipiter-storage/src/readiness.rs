//! The durable place as a dependency of `/readyz`, asked in the background (API-9.2).

use accipiter_ports::{ObjectKey, ObjectStore, PortFuture, ReadinessProbe};

/// The key the check reads. Nothing is ever written there: an absent object is an answer of the
/// store, and the store is available when it answers.
const READINESS_KEY: &str = "_accipiter/readiness";

/// The durable place, available when a read of it is answered (API-9.2). It writes nothing.
#[derive(Debug)]
pub struct StoreReadiness<S>(S);

impl<S: ObjectStore> StoreReadiness<S> {
    /// The check of the place `store`.
    #[must_use]
    pub const fn new(store: S) -> Self {
        Self(store)
    }
}

impl<S: ObjectStore> ReadinessProbe for StoreReadiness<S> {
    fn is_available(&self) -> PortFuture<'_, bool> {
        Box::pin(async move {
            let Some(key) = ObjectKey::new(READINESS_KEY) else {
                return false;
            };
            self.0.read(&key).await.is_ok()
        })
    }
}

#[cfg(test)]
mod tests;
