//! DIS-2.5: which catalogs are kept, and for whom.

#![cfg(test)]

mod common;

use std::future::pending;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Barrier};
use std::task::{Context, Poll, Waker};
use std::time::Duration;

use accipiter_catalog::{KeptCatalogs, MAX_KEPT_CATALOGS};
use accipiter_ports::{
    CatalogDocuments, CatalogKey, CatalogOutcome, Catalogs, DescribeAnswer, DescribeFailure,
    Identity, ModelPrivacy, ModelRegistryError, ModelVersion, PersonalMarks, PortFuture,
    StoreError,
};
use common::{
    Columns, dataset, description, documents, field, identity, metric, no_catalogs, version, whole,
};
use serde_json::json;

struct Kept {
    catalogs: KeptCatalogs,
    documents: CatalogDocuments,
    version: ModelVersion,
}

impl Kept {
    fn new() -> Self {
        Self {
            catalogs: no_catalogs(),
            documents: documents("{}", &[]),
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
                .keep(
                    &self.key(identity),
                    &description,
                    &Columns::of(&self.documents)
                )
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
    kept.documents = documents("{ }", &[]);
    kept.keep(&luis, "ZONES.NAME");
    assert!(!Arc::ptr_eq(&of_ana, &held(&kept, &luis)));
    kept.documents = documents("{}", &[]);
    kept.version = ModelVersion::new(&"b2".repeat(32)).unwrap();
    kept.keep(&luis, "ZONES.NAME");
    assert!(!Arc::ptr_eq(&of_ana, &held(&kept, &luis)));
}

#[test]
fn dis_2_5_a_catalog_is_of_one_model_loaded_with_one_schema() {
    let mut kept = Kept::new();
    let user = identity("ana", &[], json!({}));
    kept.keep(&user, "ZONES.NAME");
    kept.documents = documents("{ }", &[]);
    assert_eq!(kept.field(&user), None);
    kept.documents = CatalogDocuments::new(b"{}".to_vec(), b"another state".to_vec())
        .with_personal_columns(accipiter_ports::PersonalColumns::new());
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

fn block_on<T>(future: PortFuture<'_, T>) -> T {
    let runtime = tokio::runtime::Builder::new_current_thread().build();
    runtime.unwrap().block_on(future)
}

fn zones() -> DescribeAnswer {
    let zones = dataset("ZONES", &[field("ZONES.NAME")]);
    DescribeAnswer::Described(description(&[zones], &[], &[]))
}

#[test]
fn dis_2_5_64_simultaneous_requests_of_one_key_make_its_catalog_once() {
    let kept = Kept::new();
    let user = identity("ana", &["reader"], json!({}));
    let (described, together) = (AtomicUsize::new(0), Barrier::new(64));
    let ask = || {
        together.wait();
        let describe = Box::pin(async {
            described.fetch_add(1, Ordering::SeqCst);
            std::thread::sleep(Duration::from_millis(20));
            Ok(zones())
        });
        block_on(kept.catalogs.catalog(kept.key(&user), describe))
            .unwrap()
            .unwrap()
    };
    let catalogs: Vec<_> = std::thread::scope(|scope| {
        let requests: Vec<_> = (0..64).map(|_| scope.spawn(ask)).collect();
        let requests = requests.into_iter();
        requests.map(|request| request.join().unwrap()).collect()
    });
    assert_eq!(described.into_inner(), 1);
    assert!(catalogs.iter().all(|one| Arc::ptr_eq(one, &catalogs[0])));
}

#[test]
fn dis_2_5_a_request_that_is_dropped_leaves_the_making_to_the_next() {
    let kept = Kept::new();
    let user = identity("ana", &["reader"], json!({}));
    let mut context = Context::from_waker(Waker::noop());
    let mut first = kept.catalogs.catalog(kept.key(&user), Box::pin(pending()));
    let mut second = kept
        .catalogs
        .catalog(kept.key(&user), Box::pin(async { Ok(zones()) }));
    assert!(first.as_mut().poll(&mut context).is_pending());
    assert!(second.as_mut().poll(&mut context).is_pending());
    drop(first);
    assert!(matches!(
        second.as_mut().poll(&mut context),
        Poll::Ready(Ok(Some(_)))
    ));
}

#[test]
fn dis_2_5_a_model_that_was_not_described_is_asked_for_again() {
    let kept = Kept::new();
    let user = identity("ana", &["reader"], json!({}));
    let ask = |answer: Result<DescribeAnswer, DescribeFailure>| -> CatalogOutcome {
        block_on(
            kept.catalogs
                .catalog(kept.key(&user), Box::pin(async { answer })),
        )
    };
    let failure = DescribeFailure::Registry(ModelRegistryError::NotFound);
    assert_eq!(ask(Err(failure.clone())).err(), Some(failure));
    assert!(ask(Ok(DescribeAnswer::Unreadable)).unwrap().is_none());
    assert!(ask(Ok(zones())).unwrap().is_some());
    assert!(ask(Ok(DescribeAnswer::Unreadable)).unwrap().is_some());
}

/// Which of its elements the catalog of `documents` marks, and its version: the catalog of the
/// field `ZONES.NAME` and the metric `ENERGY`, described again only when it is not kept.
fn marked(kept: &Kept, documents: &CatalogDocuments) -> ([Option<bool>; 2], String) {
    let user = identity("ana", &["reader"], json!({}));
    let key = CatalogKey {
        catalog: documents,
        ..kept.key(&user)
    };
    let zones = dataset("ZONES", &[field("ZONES.NAME")]);
    let described = description(&[zones], &[metric("ENERGY", &[])], &[]);
    let describe = Box::pin(async { Ok(DescribeAnswer::Described(described)) });
    let catalog = block_on(kept.catalogs.catalog(key, describe)).unwrap();
    let page = whole(&*catalog.unwrap(), "");
    let field = page.datasets[0].fields.as_ref().unwrap()[0].personal;
    let version = page.catalog_version.as_str().to_owned();
    ([field, page.metrics[0].personal], version)
}

#[test]
fn dis_2_5_labels_that_change_alone_change_the_marks_and_the_version_of_a_kept_catalog() {
    let kept = Kept::new();
    let publications = [
        (documents("{}", &[]), [false, false]),
        (documents("{}", &[("ZONES", "NAME")]), [true, false]),
        (documents("{}", &[("METRICS", "ENERGY")]), [false, true]),
        (
            CatalogDocuments::new(b"{}".to_vec(), b"{}".to_vec()),
            [true, true],
        ),
    ];
    let mut versions = Vec::new();
    for (documents, expected) in &publications {
        let (marks, version) = marked(&kept, documents);
        assert_eq!(marks, expected.map(Some));
        assert!(!versions.contains(&version));
        versions.push(version);
    }
    // Each is kept: the labels that come back find their own catalog, on any replica.
    for ((documents, _), version) in publications.iter().zip(&versions) {
        assert_eq!(marked(&kept, documents).1, *version);
        assert_eq!(marked(&Kept::new(), documents).1, *version);
    }
    assert_eq!(format!("{:?}", kept.catalogs), "KeptCatalogs { held: 4 }");
    // A label of a table that no element reads gives the same version.
    let other = documents("{}", &[("OTHER", "NAME")]);
    assert_eq!(marked(&kept, &other).1, versions[0]);
}

/// A registry that cannot be read again.
struct Unavailable;

impl ModelPrivacy for Unavailable {
    fn marks<'a>(
        &'a self,
        _version: &'a ModelVersion,
        _catalog: &'a CatalogDocuments,
    ) -> PortFuture<'a, Result<Arc<dyn PersonalMarks>, ModelRegistryError>> {
        Box::pin(async { Err(ModelRegistryError::Storage(StoreError::Unavailable)) })
    }
}

#[test]
fn dis_1_5a_a_catalog_whose_marks_cannot_be_read_is_an_error_and_is_not_kept() {
    let kept = Kept {
        catalogs: KeptCatalogs::new(Arc::new(Unavailable)),
        ..Kept::new()
    };
    let user = identity("ana", &["reader"], json!({}));
    let describe = Box::pin(async { Ok(zones()) });
    let outcome = block_on(kept.catalogs.catalog(kept.key(&user), describe));
    let failure = DescribeFailure::Registry(ModelRegistryError::Storage(StoreError::Unavailable));
    assert_eq!(outcome.err(), Some(failure));
    assert!(kept.catalogs.kept(&kept.key(&user)).is_none());
}
