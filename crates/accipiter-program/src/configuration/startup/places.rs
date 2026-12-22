//! The places of `[storage]`, each an `s3://` bucket or a local directory (OPS-2.1, OPS-2.8,
//! ADM-10.8).

use std::path::{Path, PathBuf};

use accipiter_storage::places::{
    BucketName, MaxBytes, PlaceDeclaration, PlaceLocation, local_path_from_url,
};
use toml::{Table, Value};

use super::super::form::table_at;
use super::super::limits::byte_size;
use super::super::merged::Found;
use super::super::problem::Problem;
use super::super::secret_files::secret_reference as secret;
use super::PLACES;

/// The keys of every such place; the `max_bytes` of the durable, seals and work places has a
/// default (ADM-10.12), that of the copy of the seals has none.
const PLACE_KEYS: [&str; 2] = ["url", "max_bytes"];

/// Every missing key of the place `place`, from its `section`, and every value outside its
/// form: an `s3://` place requires `credentials`, a local place refuses them (OPS-2.8).
pub fn place_findings(place: &str, section: Option<&Table>, found: &mut Vec<Found>) {
    let path = |key: &str| format!("storage.{place}.{key}");
    for key in PLACE_KEYS {
        match section.and_then(|section| section.get(key)) {
            None if key == "url" || !PLACES.contains(&place) => {
                found.push((path(key), Problem::Required));
            }
            Some(value) if !is_place_value(place, key, value) => {
                found.push((path(key), Problem::ValueNotAllowed));
            }
            _ => {}
        }
    }
    let url = section
        .and_then(|section| section.get("url"))
        .and_then(Value::as_str);
    let local =
        url.is_some_and(|url| url.starts_with("file:") || local_place(place, url).is_some());
    match section.and_then(|section| section.get("credentials")) {
        None if !local => found.push((path("credentials"), Problem::Required)),
        Some(_) if local => found.push((path("credentials"), Problem::ValueNotAllowed)),
        Some(value) if !place_value_valid("credentials", value) => {
            found.push((path("credentials"), Problem::ValueNotAllowed));
        }
        _ => {}
    }
}

/// Whether the durable, the seals or the work place is a local directory (OPS-2.8).
pub fn declares_local_place(table: &Table) -> bool {
    let storage = table_at(table, "storage");
    PLACES.iter().any(|place| {
        storage
            .and_then(|storage| table_at(storage, place))
            .and_then(|section| section.get("url"))
            .and_then(Value::as_str)
            .is_some_and(|url| local_place(place, url).is_some())
    })
}

/// The directory of the local place `place` at `url`: `file:///<absolute path>` (OPS-2.8) or, for
/// the durable, seals and work places, the absolute path itself (ADM-10.8). `None` for any other
/// text.
fn local_place(place: &str, url: &str) -> Option<PathBuf> {
    if PLACES.contains(&place) {
        local_directory(url)
    } else {
        local_path_from_url(url)
    }
}

/// The local directory at `url`: `file:///<absolute path>`, or the absolute path itself
/// (ADM-10.8, ADM-10.13).
pub fn local_directory(url: &str) -> Option<PathBuf> {
    local_path_from_url(url).or_else(|| Path::new(url).is_absolute().then(|| url.into()))
}

/// Whether `value` has the form of the key `key` of the place `place`.
fn is_place_value(place: &str, key: &str, value: &Value) -> bool {
    match value.as_str() {
        Some(url) if key == "url" => {
            BucketName::from_url(url).is_some() || local_place(place, url).is_some()
        }
        _ => place_value_valid(key, value),
    }
}

/// Whether `value` has the form of the key `key` of a place, its `url` excepted.
pub fn place_value_valid(key: &str, value: &Value) -> bool {
    let text = value.as_str();
    match key {
        "credentials" => text.and_then(secret).is_some(),
        "max_bytes" => text.and_then(max_bytes).is_some(),
        "path" => text.is_some_and(|path| !path.is_empty()),
        _ => false,
    }
}

/// A size cap: a byte size of at least one byte.
pub fn max_bytes(text: &str) -> Option<MaxBytes> {
    byte_size(text).and_then(MaxBytes::new)
}

/// The place `place` of `section`: a local directory (OPS-2.8, ADM-10.8), else an `s3://` bucket
/// with its credentials (OPS-2.1).
pub fn place_declaration(place: &str, section: &Table) -> Option<PlaceDeclaration> {
    let text = |key: &str| section.get(key).and_then(Value::as_str);
    let url = text("url")?;
    let location = match local_place(place, url) {
        Some(path) => PlaceLocation::Local { path },
        None => PlaceLocation::S3 {
            bucket: BucketName::from_url(url)?,
            credentials: secret(text("credentials")?)?,
        },
    };
    Some(PlaceDeclaration {
        location,
        max_bytes: max_bytes(text("max_bytes")?)?,
    })
}
