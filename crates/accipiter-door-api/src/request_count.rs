//! The lane in which the door counts the operation and administration functions (LIM-2.7, OPS-5.4).

use accipiter_core::Lane;

/// The lane of the operation and administration functions (LIM-2.7).
const EMERGENCY: &str = "emergency";

/// The prefix of the paths of the administration functions (LIM-2.7).
const ADMINISTRATION: &str = "/v1/admin/";

/// Whether `path` is that of an administration function (LIM-2.7).
pub(crate) fn is_administration(path: &str) -> bool {
    path.starts_with(ADMINISTRATION)
}

/// The lane `emergency`.
pub(crate) fn emergency() -> Lane {
    Lane::new(EMERGENCY.to_owned())
}
