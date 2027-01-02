//! Reading the members of a JSON object, each absent when it has another form.

use accipiter_ports::UtcTimestamp;
use serde::de::DeserializeOwned;
use serde_json::{Map, Value, from_value};

/// A JSON object.
pub(super) type Content = Map<String, Value>;

/// The object of the member `name`.
pub(super) fn child<'a>(content: &'a Content, name: &str) -> Option<&'a Content> {
    content.get(name)?.as_object()
}

/// The text of the member `name`.
pub(super) fn text<'a>(content: &'a Content, name: &str) -> Option<&'a str> {
    content.get(name)?.as_str()
}

/// The member `name` as a `T`.
pub(super) fn value<T: DeserializeOwned>(content: &Content, name: &str) -> Option<T> {
    from_value(content.get(name)?.clone()).ok()
}

/// The instant of the member `name`.
pub(super) fn instant(content: &Content, name: &str) -> Option<UtcTimestamp> {
    let nanoseconds = text(content, name)?.parse().ok()?;
    Some(UtcTimestamp::from_unix_nanoseconds(nanoseconds))
}
