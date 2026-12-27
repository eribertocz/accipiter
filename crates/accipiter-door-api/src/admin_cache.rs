//! The two administration routes of the result cache: `GET /v1/admin/cache` and
//! `POST /v1/admin/cache/purge` (CCH-10).
//!
//! The door reads the body and writes the answers as JSON; the core records the action and calls
//! the cache (ADM-1.2, CCH-7.2).

use accipiter_contracts::cache_purge::{InvalidPurge, PurgeBody};
use accipiter_contracts::codes::ErrorCode;
use accipiter_contracts::failure::AccipiterError;
use accipiter_core::interfaces::{ManifestId, PurgeRange, SharedUsage};
use accipiter_core::{AdminReceived, CachePurge, CacheState, Identity, QueryPath, RequestId};
use accipiter_functions::RequestBody;
use accipiter_http::responses::{document_response, json_response, rendered};
use axum::http::StatusCode;
use axum::response::Response;
use serde_json::{Map, Value, json};

use crate::served::ServedFunction;

/// The answer of the cache function `function`, for `identity`, who holds `accipiter:admin`.
pub(crate) async fn answer(
    path: &QueryPath,
    received: &AdminReceived,
    identity: &Identity,
    function: ServedFunction,
    body: RequestBody<'_>,
) -> Response {
    let answered = if function == ServedFunction::PurgeCache {
        let range = match range(body, received.request_id) {
            Ok(range) => range,
            Err((code, error)) => {
                path.record_admin_rejected(received, Some(identity), code)
                    .await;
                return rendered(error, Map::new());
            }
        };
        let purge = path.purge_cache(received, identity, range).await;
        purge.map(|purge| purge_value(&purge))
    } else {
        let usage = path.cache_usage(received, identity).await;
        usage.map(|usage| usage_value(usage.as_ref()))
    };
    match answered {
        Ok(value) => json_response(StatusCode::OK, &value),
        Err(document) => document_response(&document),
    }
}

/// What `body` asks to purge, or the code and the error it is refused with. A `manifest_id` that
/// has not the form of one is of no manifest of the Mergus catalog (CCH-10.3).
fn range(
    body: RequestBody<'_>,
    request_id: RequestId,
) -> Result<PurgeRange, (ErrorCode, AccipiterError)> {
    let RequestBody::Read(bytes) = body else {
        let code = ErrorCode::RecRequestTooLarge;
        return Err((code, AccipiterError::new(code, request_id)));
    };
    let asked = PurgeBody::read(bytes).and_then(|body| match body {
        PurgeBody::All => Ok(PurgeRange::All),
        PurgeBody::Table(table) => Ok(PurgeRange::Table(table)),
        PurgeBody::Publication(manifest_id) => ManifestId::new(&manifest_id)
            .map(PurgeRange::Publication)
            .ok_or_else(|| InvalidPurge::on("manifest_id")),
    });
    asked.map_err(|invalid| {
        let code = ErrorCode::CchPurgeInvalid;
        let error = AccipiterError::new(code, request_id);
        (code, error.with_location(invalid.location))
    })
}

/// The usage as CCH-10.1 writes it; `None` for a cache that is off.
fn usage_value(state: Option<&CacheState>) -> Value {
    let partition = state.and_then(|state| state.partition.as_ref());
    let usage = state.map(|state| &state.usage);
    json!({
        "enabled": usage.is_some(),
        "partition": partition.map(|partition| json!({
            "dialect": partition.dialect,
            "engine_version": partition.engine_version,
        })),
        "memory": usage.map(|usage| json!({
            "entries": usage.memory.entries,
            "bytes": usage.memory.bytes,
            "max_bytes": usage.memory.max_bytes,
        })),
        "shared": usage.and_then(|usage| usage.shared.as_ref()).map(shared_value),
        "last_mark": usage.and_then(|usage| usage.last_mark),
    })
}

/// The shared tier as the last pass left it; before the first one nobody counted it.
fn shared_value(shared: &SharedUsage) -> Value {
    let counted = shared.counted.as_ref();
    json!({
        "entries": counted.map(|counted| counted.entries),
        "bytes": counted.map(|counted| counted.bytes),
        "max_bytes": shared.max_bytes,
        "counted_at": counted.map(|counted| counted.counted_at.rfc3339_microseconds()),
        "available": shared.available,
    })
}

/// The answer to a purge as CCH-10.2 writes it.
fn purge_value(purge: &CachePurge) -> Value {
    let purged = &purge.purged;
    json!({
        "mark": purged.mark,
        "range": purged.range.name(),
        "table_in_publication": purge.table_in_publication,
        "removed_here": purged.removed_here,
        "effective_everywhere_in_seconds": purged.effective_everywhere_in_seconds,
    })
}
