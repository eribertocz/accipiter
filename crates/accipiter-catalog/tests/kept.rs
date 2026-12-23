//! DIS-2.5: which catalogs are kept, and for whom.

#![cfg(test)]

mod common;

use std::sync::Arc;

use accipiter_catalog::{KeptCatalogs, MAX_KEPT_CATALOGS};
use accipiter_ports::{CatalogDocuments, CatalogKey, Catalogs, Identity, ModelVersion};
use common::{dataset, description, field, identity, version, whole};
use serde_json::json;

fn documents(schema: &str) -> CatalogDocuments {
    CatalogDocuments::new(schema.as_bytes().to_vec(), b"{}".to_vec())
}

struct Kept {
    catalogs: KeptCatalogs,
    documents: CatalogDocuments,
    version: ModelVersion,
}

impl Kept {
    fn new() -> Self {
        Self {
            catalogs: KeptCatalogs::new(),
            documents: documents("{}"),
            version: version(),
        }
    }

    fn key<'a>(&'a self, identity: &'a Identity) -> CatalogKey<'a> {
        CatalogKey {
            version: &self.version,
            catalog: &self.documents,
            identity,
        }
    }

    fn keep(&self, identity: &Identity, name: &str) {
        let zones = dataset("ZONES", &[field(name)]);
        let mut description = description(&[zones], &[], &[]);
        // As Menura does: another fingerprint for the permissions that give another catalog.
        description.security_fingerprint = format!("sha256:{name}");
        assert!(
            self.catalogs
                .keep(&self.key(identity), &description)
                .is_some()
        );
    }

    /// The first field of the catalog kept for `identity`.
    fn field(&self, identity: &Identity) -> Option<String> {
        let kept = self.catalogs.kept(&self.key(identity))?;
        let fields = whole(&*kept, "").datasets.remove(0).fields.unwrap();
        Some(fields[0].described.reference.as_str().to_owned())
    }
}

// Covers: behavior/discover/catalog.md#28
#[test]
fn dis_2_5_a_catalog_is_kept_for_every_role_and_attribute() {
    let kept = Kept::new();
    let north = identity("ana", &["reader"], json!({"region": "north"}));
    let south = identity("ana", &["reader"], json!({"region": "south"}));
    kept.keep(&north, "ZONES.NORTH");
    assert_eq!(kept.field(&south), None);
    kept.keep(&south, "ZONES.SOUTH");
    assert_eq!(kept.field(&north).unwrap(), "ZONES.NORTH");
    assert_eq!(kept.field(&south).unwrap(), "ZONES.SOUTH");
    let same = identity("luis", &["reader"], json!({"region": "south"}));
    assert_eq!(kept.field(&same).unwrap(), "ZONES.SOUTH");
    for other in [
        identity("ana", &["reader", "auditor"], json!({"region": "south"})),
        identity("ana", &[], json!({"region": "south"})),
        identity("ana", &["reader"], json!({"region": ["south"]})),
        identity("ana", &["reader"], json!({"region": "south", "level": 1})),
    ] {
        assert_eq!(kept.field(&other), None);
    }
}

#[test]
fn cch_8_2_users_of_the_same_permissions_share_one_catalog() {
    let mut kept = Kept::new();
    let user = |name: &str| identity(name, &["reader"], json!({"employee": name}));
    let (ana, luis, eva) = (user("ana"), user("luis"), user("eva"));
    kept.keep(&ana, "ZONES.NAME");
    kept.keep(&luis, "ZONES.NAME");
    kept.keep(&eva, "ZONES.OTHER");
    let held = |kept: &Kept, user: &Identity| kept.catalogs.kept(&kept.key(user)).unwrap();
    let of_ana = held(&kept, &ana);
    assert!(Arc::ptr_eq(&of_ana, &held(&kept, &luis)));
    assert!(!Arc::ptr_eq(&of_ana, &held(&kept, &eva)));
    // Never the catalog of another loaded model, even if Menura gives it the same version.
    kept.documents = documents("{ }");
    kept.keep(&luis, "ZONES.NAME");
    assert!(!Arc::ptr_eq(&of_ana, &held(&kept, &luis)));
    kept.documents = documents("{}");
    kept.version = ModelVersion::new(&"b2".repeat(32)).unwrap();
    kept.keep(&luis, "ZONES.NAME");
    assert!(!Arc::ptr_eq(&of_ana, &held(&kept, &luis)));
}

#[test]
fn dis_2_5_a_catalog_is_of_one_model_loaded_with_one_schema() {
    let mut kept = Kept::new();
    let user = identity("ana", &[], json!({}));
    kept.keep(&user, "ZONES.NAME");
    kept.documents = documents("{ }");
    assert_eq!(kept.field(&user), None);
    kept.documents = CatalogDocuments::new(b"{}".to_vec(), b"another state".to_vec());
    assert!(kept.field(&user).is_some());
    kept.version = ModelVersion::new(&"b2".repeat(32)).unwrap();
    assert_eq!(kept.field(&user), None);
}

#[test]
fn dis_2_5_sixty_four_are_kept_and_the_least_recently_used_leaves_first() {
    let kept = Kept::new();
    let user = |level: usize| identity("ana", &[], json!({"level": level}));
    for level in 0..MAX_KEPT_CATALOGS {
        kept.keep(&user(level), "ZONES.NAME");
    }
    assert_eq!(MAX_KEPT_CATALOGS, 64);
    assert!(kept.field(&user(0)).is_some());
    kept.keep(&user(64), "ZONES.NAME");
    assert_eq!(kept.field(&user(1)), None);
    assert!(
        (2..=64)
            .chain([0])
            .all(|level| kept.field(&user(level)).is_some())
    );
    kept.keep(&user(64), "ZONES.NAME");
    assert_eq!(format!("{:?}", kept.catalogs), "KeptCatalogs { held: 64 }");
}
