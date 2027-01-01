//! The keys whose values the reference cannot show in full: the listening address in two keys
//! and the path form of the private key of a door (ADM-10.7), and the place of Mergus, which
//! takes the place of the key shown (ADM-10.14). Every lane also takes each key that LIM-2.4a gives a
//! lane, whichever lane shows it.

use super::{SecretUse, Shape, TableShape};
use crate::configuration::limits::{LANES, WORK_LANES};

/// Adds the keys of this module to those the reference shows, and marks those that this version
/// does not offer yet, which no report proposes (ADM-2.11a, ADM-2.12).
pub(super) fn apply(root: &mut TableShape) {
    if let Some(Shape::Table(executors)) = root.keys.get_mut("executors") {
        executors.later = &["clickhouse"];
    }
    if let Some(Shape::Table(mergus)) = root.keys.get_mut("mergus") {
        mergus
            .keys
            .entry("location".to_owned())
            .or_insert(Shape::Text(SecretUse::NotAllowed));
    }
    apply_to_the_doors(root);
    apply_to_the_lanes(root);
}

/// Lets each lane take the keys that another of them or `[limits.defaults]` shows (LIM-2.4a). The
/// two that a lane of a kind of work must not have are known, so that their problem is their value
/// (LIM-2.4b).
fn apply_to_the_lanes(root: &mut TableShape) {
    let Some(Shape::Table(limits)) = root.keys.get_mut("limits") else {
        return;
    };
    let mut keys = match limits.keys.get("defaults") {
        Some(Shape::Table(defaults)) => defaults.keys.clone(),
        _ => return,
    };
    let Some(Shape::Table(lanes)) = limits.keys.get_mut("lanes") else {
        return;
    };
    let names = || LANES.into_iter().chain(WORK_LANES);
    for name in names() {
        if let Some(Shape::Table(lane)) = lanes.keys.get(name) {
            keys.extend(lane.keys.clone());
        }
    }
    for name in names() {
        if let Some(Shape::Table(lane)) = lanes.keys.get_mut(name) {
            lane.keys.clone_from(&keys);
        }
    }
}

/// Adds `listen_address` and `listen_port` to each door that HTTP serves, unless the reference
/// shows them, and lets its `tls.private_key` take the path of its file as a string (ADM-10.7,
/// MCP-2.1).
fn apply_to_the_doors(root: &mut TableShape) {
    let Some(Shape::Table(doors)) = root.keys.get_mut("doors") else {
        return;
    };
    for name in ["api", "mcp"] {
        if let Some(Shape::Table(door)) = doors.keys.get_mut(name) {
            apply_to_the_door(door);
        }
    }
}

/// [`apply_to_the_doors`] for the door `door`.
fn apply_to_the_door(door: &mut TableShape) {
    door.keys
        .entry("listen_address".to_owned())
        .or_insert(Shape::Text(SecretUse::NotAllowed));
    door.keys
        .entry("listen_port".to_owned())
        .or_insert(Shape::Integer);
    if let Some(Shape::Table(tls)) = door.keys.get_mut("tls")
        && let Some(private_key) = tls.keys.get_mut("private_key")
    {
        *private_key = Shape::Text(SecretUse::RequiredOrPath);
    }
}
