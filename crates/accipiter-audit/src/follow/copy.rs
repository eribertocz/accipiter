//! The copy of the seals (OPS-2.12): every object under `seals/` of the seals place that the
//! copy lacks, the seals and their time stamps, is written to the copy with the same bytes
//! under the same name, only if absent.

use std::collections::BTreeSet;

use accipiter_ports::{ObjectEntry, ObjectKey, ObjectStore};

/// Writes to `copy` every object of `listed`, read from `seals`, that `copy` lacks under
/// `prefix`. Answers whether the copy holds them all afterwards; a failure on one object does
/// not stop the others.
pub(super) async fn copy_missing<P: ObjectStore, Q: ObjectStore>(
    seals: &P,
    copy: &Q,
    prefix: &ObjectKey,
    listed: &[ObjectEntry],
) -> bool {
    let Ok(present) = copy.list(Some(prefix)).await else {
        return false;
    };
    let present: BTreeSet<&str> = present.iter().map(|entry| entry.key.as_str()).collect();
    let mut complete = true;
    for entry in listed
        .iter()
        .filter(|entry| !present.contains(entry.key.as_str()))
    {
        let copied = match seals.read(&entry.key).await {
            Ok(Some(stored)) => copy.create(&entry.key, stored.bytes).await.is_ok(),
            Ok(None) => true,
            Err(_) => false,
        };
        if !copied {
            tracing::warn!(object = entry.key.as_str(), "a seal could not be copied");
        }
        complete &= copied;
    }
    complete
}
