//! The places of a `serve` of the tests: every place a local directory of the test.

use std::path::Path;

use accipiter_storage::places::{
    LocalDeclaration, MaxBytes, PlaceDeclaration, PlaceLocation, StorageDeclaration,
};

use super::private_directory;

/// Every place as its own local directory under `root`.
pub(crate) fn local_storage(root: &Path) -> StorageDeclaration {
    let cap = MaxBytes::new(1 << 30).unwrap();
    let local = |name: &str| PlaceDeclaration {
        location: PlaceLocation::Local {
            path: private_directory(root, name),
        },
        max_bytes: cap,
    };
    StorageDeclaration {
        s3: None,
        durable: local("durable"),
        durable_expiry: None,
        seals: local("seals"),
        work: local("work"),
        local_temporary: LocalDeclaration {
            path: private_directory(root, "local_temp"),
            max_bytes: cap,
        },
        seals_copy: None,
    }
}
