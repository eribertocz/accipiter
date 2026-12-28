//! The lane in which the door counts each request: that of its identity, or `emergency` for an
//! administration function (LIM-2.7, OPS-5.4).

use accipiter_core::{Identity, Lane};
use accipiter_http::request_count::CountedLane;

/// The lane of the operation and administration functions (LIM-2.7).
const EMERGENCY: &str = "emergency";

/// The prefix of the paths of the administration functions (LIM-2.7).
const ADMINISTRATION: &str = "/v1/admin/";

/// Whether `path` is that of an administration function (LIM-2.7).
pub(crate) fn is_administration(path: &str) -> bool {
    path.starts_with(ADMINISTRATION)
}

/// The lane `emergency`.
pub(crate) fn emergency() -> CountedLane {
    CountedLane::new(Lane::new(EMERGENCY.to_owned()))
}

/// The lane of a request of `identity` to `path` that passed its checks: `emergency` for an
/// administration function, whose scope it holds, and the lane of its identity otherwise
/// (LIM-2.2, LIM-2.7).
pub(crate) fn counted_lane(identity: &Identity, path: &str) -> CountedLane {
    if is_administration(path) {
        emergency()
    } else {
        CountedLane::of_identity(identity)
    }
}
