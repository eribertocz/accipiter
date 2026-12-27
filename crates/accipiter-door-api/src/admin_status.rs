//! `GET /v1/admin/status`: the lanes, the main process, the memory and the circuit breakers of the
//! replica that answers (LIM-11.4a). The core records the action and gathers the status.

use accipiter_core::interfaces::{CircuitStatus, LaneStatus};
use accipiter_core::{AdminReceived, Identity, QueryPath, ReplicaStatus};
use accipiter_http::responses::{document_response, json_response};
use axum::http::StatusCode;
use axum::response::Response;
use serde_json::{Value, json};

/// The status, for `identity`, who holds `accipiter:operate`.
pub(crate) async fn answer(
    path: &QueryPath,
    received: &AdminReceived,
    identity: &Identity,
) -> Response {
    match path.replica_status(received, identity).await {
        Ok(status) => json_response(StatusCode::OK, &status_value(&status)),
        Err(document) => document_response(&document),
    }
}

/// `status` as LIM-11.4a writes it.
fn status_value(status: &ReplicaStatus) -> Value {
    let limits = &status.limits;
    let circuits = limits.circuit_breakers.iter().map(circuit_value);
    json!({
        "accipiter_version": status.accipiter_version,
        "chain_id": status.chain_id,
        "lanes": limits.lanes.iter().map(lane_value).collect::<Vec<Value>>(),
        "main_process": {
            "in_progress": status.in_progress,
            "max_in_flight_requests": status.max_in_flight_requests,
        },
        "memory": {
            "declared_bytes": limits.memory.declared_bytes,
            "budget_bytes": limits.memory.budget_bytes,
        },
        "circuit_breakers": circuits.collect::<Vec<Value>>(),
    })
}

fn lane_value(lane: &LaneStatus) -> Value {
    json!({
        "lane": lane.lane.as_str(),
        "workers": lane.workers,
        "busy": lane.busy,
        "queued": lane.queued,
        "queue_length": lane.queue_length,
        "in_progress": lane.in_progress,
    })
}

fn circuit_value(circuit: &CircuitStatus) -> Value {
    json!({
        "source": circuit.source,
        "open": circuit.is_open(),
        "retry_after_seconds": circuit.retry_after_seconds,
    })
}
