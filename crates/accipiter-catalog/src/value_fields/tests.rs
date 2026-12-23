//! The declared fields over models and publications that change: what a search covers and the
//! alarms (DIS-9.1a, DIS-9.2a, DIS-9.3).

use std::sync::atomic::{AtomicBool, Ordering};

use accipiter_ports::{
    AlarmChange, AuditError, AuditEvent, CatalogDocuments, CompilerDocument, ManifestId,
    ModelDescription, ModelRegistryError, ModelVersion, PortFuture, RecordPosition, UtcTimestamp,
};

use serde_json::json;

use super::*;
use crate::fixtures;
use crate::search::SearchSettings;
use crate::user_catalog::MadeCatalog;

/// The audit log, the active model and the publication of a test, and the personal fields of
/// each model and publication.
struct World {
    model: Mutex<ActiveModel>,
    publication: Mutex<PublicationState>,
    personal: Mutex<Vec<(char, char, &'static str)>>,
    changes: Mutex<Vec<(&'static str, AlarmChange)>>,
    audit_down: AtomicBool,
}

/// What `future`, which waits for nothing in these tests, gives.
fn ready<T>(mut future: PortFuture<'_, T>) -> T {
    let mut context = std::task::Context::from_waker(std::task::Waker::noop());
    match future.as_mut().poll(&mut context) {
        std::task::Poll::Ready(given) => given,
        std::task::Poll::Pending => panic!("it waits"),
    }
}

const FIELDS: [&str; 2] = ["ZONES.NAME", "PEOPLE.EMAIL"];
/// The most distinct values of these tests.
const MAX_DISTINCT: u32 = 3;

fn model(digit: char) -> ActiveModel {
    let version = ModelVersion::new(&digit.to_string().repeat(64)).unwrap();
    ActiveModel::new(version, UtcTimestamp::from_unix_nanoseconds(0), Vec::new())
}

fn publication(digit: char) -> AdoptedPublication {
    AdoptedPublication::new(
        ManifestId::new(&digit.to_string().repeat(32)).unwrap(),
        UtcTimestamp::from_unix_nanoseconds(0),
        CatalogDocuments::new(Vec::new(), Vec::new()),
    )
}

impl World {
    /// The declared [`FIELDS`] over a world where `PEOPLE.EMAIL` is personal in the publications
    /// `personal`.
    fn new(personal: &[char]) -> (Arc<Self>, ValueFields) {
        let personal = personal.iter().map(|digit| ('a', *digit, FIELDS[1]));
        let world = Arc::new(Self {
            model: Mutex::new(model('a')),
            publication: Mutex::new(PublicationState::Adopted(publication('1'))),
            personal: Mutex::new(personal.collect()),
            changes: Mutex::default(),
            audit_down: AtomicBool::new(false),
        });
        let services = ValueFieldServices {
            models: Arc::clone(&world) as _,
            publication: Arc::clone(&world) as _,
            privacy: Arc::clone(&world) as _,
            audit: Arc::clone(&world) as _,
        };
        let declared = FIELDS.map(str::to_owned).to_vec();
        let settings = DiscoverSettings {
            value_search_fields: DeclaredFields::new(declared).unwrap(),
            value_search_max_distinct: MAX_DISTINCT,
            ..DiscoverSettings::default()
        };
        (world, ValueFields::new(&settings, services))
    }

    fn adopt(&self, digit: char) {
        *self.publication.lock().unwrap() = PublicationState::Adopted(publication(digit));
    }

    /// The changes of the alarms since the last call, each with its type.
    fn changes(&self) -> Vec<(&'static str, AlarmChange)> {
        std::mem::take(&mut self.changes.lock().unwrap())
    }
}

impl ActiveModels for World {
    fn active_model(&self) -> PortFuture<'_, Result<ActiveModelState, ModelRegistryError>> {
        let model = self.model.lock().unwrap().clone();
        Box::pin(async { Ok(ActiveModelState::Active(model)) })
    }
}

impl CurrentPublication for World {
    fn current(&self) -> PublicationState {
        self.publication.lock().unwrap().clone()
    }
}

impl FieldPrivacy for World {
    fn known_not_personal<'a>(
        &'a self,
        model: &'a ActiveModel,
        publication: &'a AdoptedPublication,
        references: &'a [String],
    ) -> PortFuture<'a, Vec<bool>> {
        let personal = self.personal.lock().unwrap();
        let is_personal = |reference: &String| {
            personal.iter().any(|(version, manifest_id, field)| {
                model.version().as_str().starts_with(*version)
                    && publication.manifest_id().as_str().starts_with(*manifest_id)
                    && field == reference
            })
        };
        let known = references.iter().map(|field| !is_personal(field)).collect();
        Box::pin(std::future::ready(known))
    }
}

impl AuditTrail for World {
    fn record<'a>(
        &'a self,
        event: &'a AuditEvent,
    ) -> PortFuture<'a, Result<RecordPosition, AuditError>> {
        Box::pin(async move {
            if self.audit_down.load(Ordering::SeqCst) {
                return Err(AuditError::Unavailable);
            }
            let AuditEvent::Alarm(alarm) = event else {
                panic!("only alarms are recorded");
            };
            let change = (alarm.alarm_type, alarm.change);
            self.changes.lock().unwrap().push(change);
            Ok(position())
        })
    }
}

/// The catalog of a user with the permissions `permissions`, who sees the fields `fields`, each a
/// reference and a type.
fn catalog(permissions: &str, fields: &[(&str, &str)]) -> MadeCatalog {
    let datasets: Vec<_> = fields
        .iter()
        .map(|(reference, kind)| {
            let (dataset, _) = reference.split_once('.').unwrap();
            let field = json!({
                "reference": reference, "logical_type": { "kind": kind },
                "is_time": false, "time_grains": [],
            });
            json!({ "name": dataset, "fields": [field] })
        })
        .collect();
    let description = ModelDescription {
        model_hash: "m".to_owned(),
        security_fingerprint: permissions.to_owned(),
        document: CompilerDocument::new(fixtures::description(&json!(datasets))),
    };
    let settings = Arc::new(SearchSettings::default());
    MadeCatalog::new(model('a').version(), &description, &settings).unwrap()
}

/// The catalog of a user who sees both [`FIELDS`], of type `text`.
fn both() -> MadeCatalog {
    catalog("both", &FIELDS.map(|field| (field, "text")))
}

/// A search over the model `a` and a publication.
struct Search<'a> {
    model: ActiveModel,
    publication: AdoptedPublication,
    catalog: &'a MadeCatalog,
}

impl<'a> Search<'a> {
    fn over(publication_digit: char, catalog: &'a MadeCatalog) -> Self {
        Self {
            model: model('a'),
            publication: publication(publication_digit),
            catalog,
        }
    }

    fn scope(&self) -> ValueSearchScope<'_> {
        ValueSearchScope {
            model: &self.model,
            publication: &self.publication,
            catalog: self.catalog,
        }
    }

    /// The cost of the search, the fields read and those known to be too large.
    fn covers(&self, fields: &ValueFields) -> (usize, Vec<String>, Vec<String>) {
        let searched = ready(fields.fields(&self.scope()));
        let (mut read, mut too_large) = (Vec::new(), Vec::new());
        for field in searched.fields {
            match field {
                SearchedField::Read { reference, .. } => read.push(reference),
                SearchedField::TooLarge { reference } => too_large.push(reference),
            }
        }
        (searched.cost, read, too_large)
    }

    fn read(&self, fields: &ValueFields) -> Vec<String> {
        self.covers(fields).1
    }
}

const EXCLUDED: &str = "value_search_field_excluded";
const TOO_LARGE: &str = "value_search_field_too_large";
use AlarmChange::{Closed, Opened};

// Covers: behavior/discover/search.md#3
// Covers: behavior/discover/search.md#13
#[tokio::test]
async fn dis_9_2a_a_new_publication_takes_a_field_out_at_once_and_another_returns_it() {
    let (world, fields) = World::new(&['2']);
    let user = both();
    fields.advance().await;
    assert_eq!(world.changes(), []);
    world.adopt('2');
    // Before the check in the background: a search does not wait for it.
    assert_eq!(Search::over('2', &user).read(&fields), [FIELDS[0]]);
    fields.advance().await;
    assert_eq!(world.changes(), [(EXCLUDED, Opened)]);
    world.adopt('3');
    assert_eq!(Search::over('3', &user).read(&fields), FIELDS);
    fields.advance().await;
    assert_eq!(world.changes(), [(EXCLUDED, Closed)]);
}

#[tokio::test]
async fn dis_9_2a_a_new_model_is_checked_too() {
    let (world, fields) = World::new(&['1']);
    fields.advance().await;
    *world.model.lock().unwrap() = model('b');
    fields.advance().await;
    let expected = [(EXCLUDED, Opened), (EXCLUDED, Closed)];
    assert_eq!(world.changes(), expected);
}

// Covers: behavior/discover/search.md#21
#[tokio::test]
async fn dis_9_2a_a_session_pinned_to_a_publication_where_the_field_is_personal_does_not_read_it() {
    let (world, fields) = World::new(&['1']);
    world.adopt('2');
    fields.advance().await;
    let user = catalog("user", &[(FIELDS[0], "integer"), (FIELDS[1], "text")]);
    assert_eq!(Search::over('1', &user).read(&fields), [""; 0]);
    fields.advance().await;
    assert_eq!(world.changes(), []);
}

// Covers: behavior/discover/search.md#14
#[tokio::test]
async fn dis_9_2a_the_type_a_search_finds_opens_and_closes_the_alarm() {
    let (world, fields) = World::new(&[]);
    fields.advance().await;
    for (kind, read, change) in [("integer", 0, Opened), ("text", 1, Closed)] {
        let user = catalog("user", &[(FIELDS[0], kind), ("OTHER.FIELD", "integer")]);
        let (cost, fields_read, _) = Search::over('1', &user).covers(&fields);
        assert_eq!((cost, fields_read.len()), (1, read));
        fields.advance().await;
        assert_eq!(world.changes(), [(EXCLUDED, change)]);
    }
}

#[tokio::test]
async fn dis_9_1a_the_cost_is_every_declared_field_of_the_catalog_of_the_user() {
    let (_, fields) = World::new(&['1']);
    let seen = |catalog: &MadeCatalog| Search::over('1', catalog).covers(&fields).0;
    assert_eq!(seen(&both()), 2, "a personal field counts too");
    assert_eq!(seen(&catalog("one", &[(FIELDS[1], "text")])), 1);
    assert_eq!(seen(&catalog("none", &[("OTHER.FIELD", "text")])), 0);
}

#[tokio::test]
async fn dis_9_4a_a_list_asks_for_two_values_more_than_the_maximum() {
    let (_, fields) = World::new(&[]);
    let user = both();
    let searched = fields.fields(&Search::over('1', &user).scope()).await;
    for (field, expected) in searched.fields.iter().zip(FIELDS) {
        let SearchedField::Read {
            reference,
            dataset,
            question: accipiter_contracts::documents::request::RequestForm::Query(question),
        } = field
        else {
            panic!("a list that is read, not {field:?}");
        };
        assert_eq!(reference, expected);
        assert_eq!(dataset, expected.split_once('.').unwrap().0);
        let extension = &question["nonportable_extensions"][0]["data"];
        assert_eq!(extension["limit"], json!(MAX_DISTINCT + 2));
        assert_eq!(extension.get("filters"), None);
    }
}

// Covers: behavior/discover/search.md#6
#[tokio::test]
async fn dis_9_3_a_field_with_too_many_values_is_remembered_for_its_permissions_only() {
    let (world, fields) = World::new(&[]);
    fields.advance().await;
    let (wide, narrow) = (both(), catalog("narrow", &[(FIELDS[0], "text")]));
    let search = Search::over('1', &wide);
    assert!(fields.admits(&search.scope(), FIELDS[0], 3));
    assert!(!fields.admits(&search.scope(), FIELDS[0], 4));
    let expected = (2, vec![FIELDS[1].to_owned()], vec![FIELDS[0].to_owned()]);
    assert_eq!(search.covers(&fields), expected);
    assert_eq!(Search::over('1', &narrow).read(&fields), [FIELDS[0]]);
    assert_eq!(Search::over('2', &wide).read(&fields), FIELDS);
    fields.advance().await;
    assert_eq!(world.changes(), [(TOO_LARGE, Opened)]);
}

#[tokio::test]
async fn dis_9_3_the_alarm_closes_when_a_later_publication_has_fewer_values() {
    let (world, fields) = World::new(&['3']);
    fields.advance().await;
    let (wide, narrow) = (both(), catalog("narrow", &[(FIELDS[1], "text")]));
    fields.admits(&Search::over('1', &wide).scope(), FIELDS[1], 4);
    fields.admits(&Search::over('1', &narrow).scope(), FIELDS[1], 1);
    fields.advance().await;
    assert_eq!(world.changes(), [(TOO_LARGE, Opened)], "still too large");
    world.adopt('2');
    fields.advance().await;
    assert_eq!(world.changes(), [], "nobody has read it yet");
    fields.admits(&Search::over('2', &wide).scope(), FIELDS[1], 2);
    fields.advance().await;
    assert_eq!(world.changes(), [(TOO_LARGE, Closed)]);
    fields.admits(&Search::over('2', &wide).scope(), FIELDS[1], 4);
    fields.advance().await;
    world.changes();
    world.adopt('3');
    fields.advance().await;
    let expected = [(EXCLUDED, Opened), (TOO_LARGE, Closed)];
    assert_eq!(
        world.changes(),
        expected,
        "a personal field is only left out"
    );
}

#[tokio::test]
async fn dis_9_3_at_most_1_000_fields_are_remembered_and_the_first_leaves_first() {
    let (_, fields) = World::new(&[]);
    let names: Vec<String> = (0..=1_000).map(|user| format!("user-{user}")).collect();
    let users: Vec<_> = names
        .iter()
        .map(|name| catalog(name, &[(FIELDS[0], "text")]))
        .collect();
    for user in &users {
        fields.admits(&Search::over('1', user).scope(), FIELDS[0], 4);
    }
    let read = |user: &MadeCatalog| Search::over('1', user).read(&fields).len();
    assert_eq!(users.first().map(read), Some(1));
    assert_eq!(users.get(1).map(read), Some(0));
    assert_eq!(users.last().map(read), Some(0));
}

#[tokio::test]
async fn dis_9_2a_an_alarm_the_audit_log_does_not_confirm_is_tried_again() {
    let (world, fields) = World::new(&['1']);
    world.audit_down.store(true, Ordering::SeqCst);
    fields.advance().await;
    world.audit_down.store(false, Ordering::SeqCst);
    fields.advance().await;
    fields.advance().await;
    assert_eq!(world.changes(), [(EXCLUDED, Opened)]);
}

#[tokio::test]
async fn dis_9_2a_without_a_publication_nothing_is_checked() {
    let (world, fields) = World::new(&['1']);
    *world.publication.lock().unwrap() = PublicationState::None;
    fields.advance().await;
    assert_eq!(world.changes(), []);
}

fn position() -> RecordPosition {
    RecordPosition {
        chain_id: "accipiter-0/test".to_owned(),
        seq: std::num::NonZeroU64::MIN,
        hash: format!("sha256:{}", "0".repeat(64)),
        recorded_at: UtcTimestamp::from_unix_nanoseconds(0),
    }
}
