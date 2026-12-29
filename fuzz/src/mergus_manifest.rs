//! The parsing of a Mergus manifest, and of the pointer that names it (SES-6). What cannot be read
//! is a typed failure, so only a crash and a time-out are findings here.

use accipiter_ports::ManifestId;
use accipiter_session::{MergusEnvironment, read_manifest, read_pointer};
use serde_json::Value;

use crate::helpers::session::world::{MemoryCatalog, SCHEMA_KEY, STATE_KEY};
use crate::runtime;

const ENVIRONMENT: &str = "prod";

/// The manifest that an input without an identifier of its own is read as.
const OTHER_MANIFEST: &str = "00f067aa0ba902b7a3ce929d0e0e4736";

/// The identifier that the manifest `input` gives itself, or [`OTHER_MANIFEST`].
fn named(input: &[u8]) -> Option<ManifestId> {
    let document = serde_json::from_slice::<Value>(input).ok();
    let own = document
        .as_ref()
        .and_then(|document| document.get("manifest_id")?.as_str())
        .and_then(ManifestId::new);
    own.or_else(|| ManifestId::new(OTHER_MANIFEST))
}

/// Reads `input` as the pointer of an environment, and as the manifest that a pointer names.
pub fn mergus_manifest(input: &[u8]) {
    let (Some(manifest), Some(environment)) = (named(input), MergusEnvironment::new(ENVIRONMENT))
    else {
        return;
    };
    let catalog = MemoryCatalog::default();
    if let Ok(mut objects) = catalog.objects.lock() {
        objects.extend([
            (format!("envs/{ENVIRONMENT}/latest"), input.to_vec()),
            (
                format!("manifests/{}.json", manifest.as_str()),
                input.to_vec(),
            ),
            (SCHEMA_KEY.to_owned(), b"catalog schema".to_vec()),
            (STATE_KEY.to_owned(), b"catalog state".to_vec()),
        ]);
    }
    runtime().block_on(async {
        let _ = read_pointer(&catalog, &environment).await;
        if let Ok(publication) = read_manifest(&catalog, &manifest).await {
            let _ = publication.manifest();
        }
    });
}
