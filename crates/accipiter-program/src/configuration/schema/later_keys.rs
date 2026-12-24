//! The keys whose values the reference cannot show in full: the listening address in two keys
//! and the path form of the private key of the door (ADM-10.7), and the place of Mergus, which
//! takes the place of the key shown (ADM-10.14).

use super::{SecretUse, Shape, TableShape};

/// Adds the keys of this module to those the reference shows.
pub(super) fn apply(root: &mut TableShape) {
    if let Some(Shape::Table(mergus)) = root.keys.get_mut("mergus") {
        mergus
            .keys
            .entry("location".to_owned())
            .or_insert(Shape::Text(SecretUse::NotAllowed));
    }
    apply_to_the_door(root);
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
