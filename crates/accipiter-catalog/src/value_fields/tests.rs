//! The check of the declared fields over models and publications that change (DIS-9.2a).

use std::sync::atomic::{AtomicBool, Ordering};

use accipiter_ports::{
    AlarmChange, AuditError, AuditEvent, CatalogDocuments, ModelRegistryError, PortFuture,
    RecordPosition, UtcTimestamp,
};

use super::*;

/// The audit log, the active model and the publication of a test, and the personal fields of
/// each model and publication.
struct World {
    model: Mutex<ActiveModel>,
    publication: Mutex<PublicationState>,
    personal: Mutex<Vec<(char, char, &'static str)>>,
    changes: Mutex<Vec<AlarmChange>>,
    audit_down: AtomicBool,
}

const FIELDS: [&str; 2] = ["ZONES.NAME", "PEOPLE.EMAIL"];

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
        let declared = DeclaredFields::new(FIELDS.map(str::to_owned).to_vec()).unwrap();
        (world, ValueFields::new(declared, services))
    }

    fn adopt(&self, digit: char) {
        *self.publication.lock().unwrap() = PublicationState::Adopted(publication(digit));
    }

    /// The changes of the alarms since the last call.
    fn changes(&self) -> Vec<AlarmChange> {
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
    fn known_not_personal(
        &self,
        model: &ActiveModel,
        publication: &AdoptedPublication,
        references: &[String],
    ) -> Vec<bool> {
        let personal = self.personal.lock().unwrap();
        let is_personal = |reference: &String| {
            personal.iter().any(|(version, manifest_id, field)| {
                model.version().as_str().starts_with(*version)
                    && publication.manifest_id().as_str().starts_with(*manifest_id)
                    && field == reference
            })
        };
        references.iter().map(|field| !is_personal(field)).collect()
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
            let AuditEvent::Alarm { alarm_type, change } = event else {
                panic!("only alarms are recorded");
            };
            assert_eq!(*alarm_type, "value_search_field_excluded");
            self.changes.lock().unwrap().push(*change);
            Ok(position())
        })
    }
}

#[tokio::test]
async fn dis_9_2_a_personal_field_is_never_readable_and_its_alarm_opens_once() {
    let (world, fields) = World::new(&['1']);
    assert_eq!(fields.readable(&model('a'), &publication('1')), [FIELDS[0]]);
    fields.advance().await;
    fields.advance().await;
    assert_eq!(world.changes(), [AlarmChange::Opened]);
}

#[tokio::test]
async fn dis_9_2a_a_new_publication_takes_a_field_out_at_once_and_another_returns_it() {
    let (world, fields) = World::new(&['2']);
    fields.advance().await;
    assert_eq!(world.changes(), []);
    world.adopt('2');
    // Before the check in the background: a search does not wait for it.
    assert_eq!(fields.readable(&model('a'), &publication('2')), [FIELDS[0]]);
    fields.advance().await;
    assert_eq!(world.changes(), [AlarmChange::Opened]);
    world.adopt('3');
    assert_eq!(fields.readable(&model('a'), &publication('3')), FIELDS);
    fields.advance().await;
    assert_eq!(world.changes(), [AlarmChange::Closed]);
}

#[tokio::test]
async fn dis_9_2a_a_new_model_is_checked_too() {
    let (world, fields) = World::new(&['1']);
    fields.advance().await;
    *world.model.lock().unwrap() = model('b');
    fields.advance().await;
    let expected = [AlarmChange::Opened, AlarmChange::Closed];
    assert_eq!(world.changes(), expected);
}

#[tokio::test]
async fn dis_9_2a_a_session_pinned_to_a_publication_where_the_field_is_personal_does_not_read_it() {
    let (world, fields) = World::new(&['1']);
    world.adopt('2');
    fields.advance().await;
    assert_eq!(fields.readable(&model('a'), &publication('1')), [FIELDS[0]]);
    fields.note_type(&model('a'), &publication('1'), FIELDS[0], false);
    fields.advance().await;
    assert_eq!(world.changes(), []);
}

#[tokio::test]
async fn dis_9_2a_the_type_a_search_finds_opens_and_closes_the_alarm() {
    let (world, fields) = World::new(&[]);
    fields.advance().await;
    for (is_text, change) in [(false, AlarmChange::Opened), (true, AlarmChange::Closed)] {
        fields.note_type(&model('a'), &publication('1'), FIELDS[0], is_text);
        fields.note_type(&model('a'), &publication('1'), "OTHER.FIELD", false);
        fields.advance().await;
        assert_eq!(world.changes(), [change]);
    }
}

#[tokio::test]
async fn dis_9_2a_an_alarm_the_audit_log_does_not_confirm_is_tried_again() {
    let (world, fields) = World::new(&['1']);
    world.audit_down.store(true, Ordering::SeqCst);
    fields.advance().await;
    world.audit_down.store(false, Ordering::SeqCst);
    fields.advance().await;
    fields.advance().await;
    assert_eq!(world.changes(), [AlarmChange::Opened]);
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
