//! The keys whose values the reference cannot show in full: the listening address in two keys
//! and the path form of the private key of the door (ADM-10.7), and the place of Mergus, which
//! takes the place of the key shown (ADM-10.14). Every lane also takes each key that LIM-2.4a gives a
//! lane, whichever lane shows it.

use super::{SecretUse, Shape, TableShape};
use crate::configuration::limits::LANES;

/// Adds the keys of this module to those the reference shows.
pub(super) fn apply(root: &mut TableShape) {
    if let Some(Shape::Table(mergus)) = root.keys.get_mut("mergus") {
        mergus
            .keys
            .entry("location".to_owned())
            .or_insert(Shape::Text(SecretUse::NotAllowed));
    }
    apply_to_the_door(root);
    apply_to_the_lanes(root);
}

/// Lets each lane of 0.9.0 take the keys that another of them or `[limits.defaults]` shows
/// (LIM-2.4a).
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
    for name in LANES {
        if let Some(Shape::Table(lane)) = lanes.keys.get(name) {
            keys.extend(lane.keys.clone());
        }
    }
    for name in LANES {
        if let Some(Shape::Table(lane)) = lanes.keys.get_mut(name) {
            lane.keys.clone_from(&keys);
        }
    }
}

/// Adds `doors.api.listen_address` and `doors.api.listen_port`, unless the reference shows them,
/// and lets `doors.api.tls.private_key` take the path of its file as a string.
fn apply_to_the_door(root: &mut TableShape) {
    let Some(Shape::Table(doors)) = root.keys.get_mut("doors") else {
        return;
    };
    let Some(Shape::Table(api)) = doors.keys.get_mut("api") else {
        return;
    };
    api.keys
        .entry("listen_address".to_owned())
        .or_insert(Shape::Text(SecretUse::NotAllowed));
    api.keys
        .entry("listen_port".to_owned())
        .or_insert(Shape::Integer);
    if let Some(Shape::Table(tls)) = api.keys.get_mut("tls")
        && let Some(private_key) = tls.keys.get_mut("private_key")
    {
        *private_key = Shape::Text(SecretUse::RequiredOrPath);
    }
}
