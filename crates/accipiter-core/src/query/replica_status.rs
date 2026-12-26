//! The status of the replica that answers, for an operator: its lanes, the requests in progress in
//! its main process, its memory and its circuit breakers (LIM-11.4a). It names no user. It is
//! recorded like every administration action (ADM-1.2).

use accipiter_contracts::documents::error::ErrorDocument;
use accipiter_ports::{Identity, LimitsStatus, Status};

use super::administration::admin_action;
use super::capabilities::ACCIPITER_VERSION;
use super::{AdminReceived, QueryPath};

/// The status of one replica (LIM-11.4a).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReplicaStatus {
    /// The version of Accipiter.
    pub accipiter_version: &'static str,
    /// The chain of the audit log this replica writes, which tells it from the others (AUD-3.5).
    pub chain_id: String,
    /// The requests in progress in the main process, the one that asks among them.
    pub in_progress: u64,
    /// The most requests in progress at once (LIM-10.1).
    pub max_in_flight_requests: u32,
    /// The lanes, the memory and the circuit breakers.
    pub limits: LimitsStatus,
}

impl QueryPath {
    /// The status of this replica, asked by `received` for `identity`, who holds
    /// `accipiter:operate` (LIM-11.4).
    ///
    /// # Errors
    ///
    /// `ACC_AUD_UNAVAILABLE` when the start record is not confirmed (AUD-1.2).
    pub async fn replica_status(
        &self,
        received: &AdminReceived,
        identity: &Identity,
    ) -> Result<ReplicaStatus, Box<ErrorDocument>> {
        let action = admin_action(received, Some(identity));
        let position = self.start_action(received, &action).await?;
        let status = ReplicaStatus {
            accipiter_version: ACCIPITER_VERSION,
            chain_id: position.chain_id,
            in_progress: self.places.in_progress(),
            max_in_flight_requests: self.client_limits().max_in_flight_requests,
            limits: self.components.limits.status(),
        };
        self.end_action(action, Status::Ok).await;
        Ok(status)
    }
}
