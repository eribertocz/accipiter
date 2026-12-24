//! The keys of the Mergus catalog layout (MG-REQ-0245.2, MG-REQ-0245.3, MG-REQ-0253.4), relative
//! to the catalog root `mergus.catalog_url`.

use std::fmt::Write as _;

use accipiter_ports::{ManifestId, ObjectKey};

/// The environment of `mergus.environment` whose pointer Accipiter reads: one segment of a key.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MergusEnvironment(ObjectKey);

impl MergusEnvironment {
    /// The environment `name`, or `None` when it is not one segment of an object key: empty,
    /// with a `/`, starting with `.`, or with a `\` or a control character.
    #[must_use]
    pub fn new(name: &str) -> Option<Self> {
        if name.contains('/') {
            return None;
        }
        ObjectKey::new(name).map(Self)
    }

    /// The name.
    #[must_use]
    pub fn as_str(&self) -> &str {
        self.0.as_str()
    }
}

/// The two kinds of catalog document (MG-REQ-0245.2).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum DocumentKind {
    /// `catalog_schema`.
    Schema,
    /// `catalog_state`.
    State,
}

/// `envs/<environment>/latest`.
pub(super) fn pointer(environment: &MergusEnvironment) -> Option<ObjectKey> {
    ObjectKey::new(&format!("envs/{}/latest", environment.as_str()))
}

/// `envs/<environment>/withdrawn`, which holds the markers of the withdrawn publications
/// (MG-REQ-0256).
pub(super) fn withdrawn(environment: &MergusEnvironment) -> Option<ObjectKey> {
    ObjectKey::new(&format!("envs/{}/withdrawn", environment.as_str()))
}

/// The manifest that the marker at `key` withdraws, `<folder>/<manifest_id>.json` (MG-REQ-0256);
/// `None` for an object that is not a marker.
pub(super) fn marked(folder: &ObjectKey, key: &ObjectKey) -> Option<ManifestId> {
    let name = key.as_str().strip_prefix(folder.as_str())?;
    ManifestId::new(name.strip_prefix('/')?.strip_suffix(".json")?)
}

/// `manifests/<manifest_id>.json`.
pub(super) fn manifest(id: &ManifestId) -> Option<ObjectKey> {
    ObjectKey::new(&format!("manifests/{}.json", id.as_str()))
}

/// `<encoded origin>/schema/<encoded snapshot>.json` or `…/state/…`, or `None` when the origin
/// or the snapshot is empty.
pub(super) fn document(kind: DocumentKind, origin: &str, snapshot: &str) -> Option<ObjectKey> {
    let directory = match kind {
        DocumentKind::Schema => "schema",
        DocumentKind::State => "state",
    };
    ObjectKey::new(&format!(
        "{}/{directory}/{}.json",
        encode(origin),
        encode(snapshot)
    ))
}

/// A value encoded for a path (MG-REQ-0245.3): ASCII letters, digits, `-` and `_` are kept,
/// every other byte of the UTF-8 text is `%` and two upper-case hexadecimal digits.
fn encode(value: &str) -> String {
    let mut encoded = String::with_capacity(value.len());
    for byte in value.bytes() {
        if byte.is_ascii_alphanumeric() || byte == b'-' || byte == b'_' {
            encoded.push(char::from(byte));
        } else {
            let _ = write!(encoded, "%{byte:02X}");
        }
    }
    encoded
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ses_6_2_the_layout_keys_of_the_mergus_catalog() {
        let environment = MergusEnvironment::new("prod").unwrap();
        assert_eq!(pointer(&environment).unwrap().as_str(), "envs/prod/latest");
        let id = ManifestId::new("4bf92f3577b34da6a3ce929d0e0e4736").unwrap();
        assert_eq!(
            manifest(&id).unwrap().as_str(),
            "manifests/4bf92f3577b34da6a3ce929d0e0e4736.json"
        );
        assert_eq!(
            document(DocumentKind::Schema, "ducklake:prod", "42")
                .unwrap()
                .as_str(),
            "ducklake%3Aprod/schema/42.json"
        );
        assert_eq!(
            document(DocumentKind::State, "a.b/c", "ñ")
                .unwrap()
                .as_str(),
            "a%2Eb%2Fc/state/%C3%B1.json"
        );
        assert_eq!(document(DocumentKind::State, "", "42"), None);
    }

    #[test]
    fn ses_6_8_a_marker_names_the_manifest_it_withdraws() {
        let folder = withdrawn(&MergusEnvironment::new("prod").unwrap()).unwrap();
        assert_eq!(folder.as_str(), "envs/prod/withdrawn");
        let id = "4bf92f3577b34da6a3ce929d0e0e4736";
        let named = |key: String| marked(&folder, &ObjectKey::new(&key).unwrap());
        let found = named(format!("envs/prod/withdrawn/{id}.json")).unwrap();
        assert_eq!(found.as_str(), id);
        for other in [
            format!("envs/prod/withdrawn/{id}"),
            format!("envs/prod/withdrawn/more/{id}.json"),
            format!("envs/test/withdrawn/{id}.json"),
            "envs/prod/withdrawn/readme.json".to_owned(),
        ] {
            assert_eq!(named(other.clone()), None, "{other}");
        }
    }

    #[test]
    fn ses_6_2_an_environment_is_one_segment() {
        assert_eq!(MergusEnvironment::new("prod").unwrap().as_str(), "prod");
        for name in ["", "a/b", "..", ".hidden", "line\nbreak", "a\\b"] {
            assert_eq!(MergusEnvironment::new(name), None, "{name:?}");
        }
    }
}
