//! The durable place as the expiry of the audit log opens it, on local directories (OPS-2.2,
//! AUD-9.9): the only place that deletes there.

#![cfg(test)]

use std::fs;
use std::path::PathBuf;
use std::sync::Arc;

use accipiter_ports::{
    ConditionalWrite, DurableExpiryStore, ObjectKey, ObjectStore, TestClock, UtcTimestamp,
};
use accipiter_storage::places::{
    LocalDeclaration, MaxBytes, PlaceDeclaration, PlaceLocation, Places, StorageDeclaration,
};
use accipiter_storage::secrets::SecretsDirectory;

fn block_on<F: std::future::Future>(future: F) -> F::Output {
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap()
        .block_on(future)
}

/// A new directory under the temporary directory, readable by its owner only.
fn directory(name: &str) -> PathBuf {
    let path = std::env::temp_dir().join(format!(
        "accipiter-expiry-place-{}-{name}",
        std::process::id()
    ));
    if path.exists() {
        fs::remove_dir_all(&path).unwrap();
    }
    fs::create_dir_all(&path).unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(&path, fs::Permissions::from_mode(0o700)).unwrap();
    }
    path
}

fn local_places(root: &str) -> Places {
    let max_bytes = MaxBytes::new(1 << 20).unwrap();
    let place = |name: &str| PlaceDeclaration {
        location: PlaceLocation::Local {
            path: directory(&format!("{root}-{name}")),
        },
        max_bytes,
    };
    let declaration = StorageDeclaration {
        s3: None,
        durable: place("durable"),
        durable_expiry: None,
        seals: place("seals"),
        work: place("work"),
        local_temporary: LocalDeclaration {
            path: directory(&format!("{root}-local-temp")),
            max_bytes,
        },
        seals_copy: None,
    };
    let secrets = SecretsDirectory::open(directory(&format!("{root}-secrets"))).unwrap();
    let clock = Arc::new(TestClock::new(UtcTimestamp::from_unix_nanoseconds(0)));
    block_on(Places::open(&declaration, &secrets, clock)).unwrap()
}

/// On a local durable place the expiry deletes as the process writes, through a place of its
/// own; the durable place itself has no deletion (OPS-2.2, AUD-9.9).
#[test]
fn ops_2_2_only_the_expiry_place_deletes_in_the_durable_place() {
    let places = local_places("deletes");
    let key = ObjectKey::new("audit/chain/00000000000000000001.json").unwrap();
    let durable = places.durable();
    assert!(matches!(
        block_on(ObjectStore::create(durable, &key, b"[]".to_vec())),
        Ok(ConditionalWrite::Written(_))
    ));
    assert!(!places.durable_is_object_storage());
    let expiry = places.durable_expiry().unwrap();
    block_on(expiry.delete(&key)).unwrap();
    assert_eq!(block_on(ObjectStore::read(durable, &key)).unwrap(), None);
    block_on(expiry.delete(&key)).unwrap();
}
