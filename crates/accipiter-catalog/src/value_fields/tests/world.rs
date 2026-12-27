//! The models, the publications and the users of the tests, and the alarms they raise.

use std::sync::atomic::{AtomicBool, Ordering};

use accipiter_ports::{
    AlarmChange, AuditError, AuditEvent, CatalogDocuments, CompilerDocument, ManifestId,
    ModelDescription, ModelRegistryError, ModelVersion, PersonalMarks, PortFuture, RecordPosition,
    UtcTimestamp,
};

use serde_json::json;

use super::super::*;
use crate::fixtures;
use crate::search::SearchSettings;
use crate::user_catalog::MadeCatalog;

/// The audit log, the active model and the publication of a test, and the personal fields of
/// each model and publication.
pub(super) struct World {
    pub(super) model: Mutex<ActiveModel>,
    pub(super) publication: Mutex<PublicationState>,
    personal: Mutex<Vec<(char, char, &'static str)>>,
    changes: Mutex<Vec<(&'static str, AlarmChange)>>,
    pub(super) audit_down: AtomicBool,
}

/// What `future`, which waits for nothing in these tests, gives.
pub(super) fn ready<T>(mut future: PortFuture<'_, T>) -> T {
    let mut context = std::task::Context::from_waker(std::task::Waker::noop());
    match future.as_mut().poll(&mut context) {
        std::task::Poll::Ready(given) => given,
        std::task::Poll::Pending => panic!("it waits"),
    }
}

pub(super) const FIELDS: [&str; 2] = ["ZONES.NAME", "PEOPLE.EMAIL"];
/// The most distinct values of these tests.
pub(super) const MAX_DISTINCT: u32 = 3;

pub(super) fn model(digit: char) -> ActiveModel {
    let version = ModelVersion::new(&digit.to_string().repeat(64)).unwrap();
    ActiveModel::new(version, UtcTimestamp::from_unix_nanoseconds(0), Vec::new())
}

pub(super) fn publication(digit: char) -> AdoptedPublication {
    AdoptedPublication::new(
        ManifestId::new(&digit.to_string().repeat(32)).unwrap(),
        UtcTimestamp::from_unix_nanoseconds(0),
        CatalogDocuments::new(Vec::new(), Vec::new()),
    )
}

impl World {
    /// The declared [`FIELDS`] over a world where `PEOPLE.EMAIL` is personal in the publications
    /// `personal`.
    pub(super) fn new(personal: &[char]) -> (Arc<Self>, ValueFields) {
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

    pub(super) fn adopt(&self, digit: char) {
        *self.publication.lock().unwrap() = PublicationState::Adopted(publication(digit));
    }

    /// The changes of the alarms since the last call, each with its type.
    pub(super) fn changes(&self) -> Vec<(&'static str, AlarmChange)> {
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

    fn is_withdrawn(&self, _manifest_id: &ManifestId) -> bool {
        false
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

/// Marks that these tests do not read: a search by value asks [`FieldPrivacy`].
struct NonePersonal;

impl PersonalMarks for NonePersonal {
    fn is_personal_field(&self, _reference: &str) -> bool {
        false
    }

    fn is_personal_metric(&self, _reference: &str) -> bool {
        false
    }
}

/// The catalog of a user with the permissions `permissions`, who sees the fields `fields`, each a
/// reference and a type.
pub(super) fn catalog(permissions: &str, fields: &[(&str, &str)]) -> MadeCatalog {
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
    MadeCatalog::new(model('a').version(), &description, &NonePersonal, &settings).unwrap()
}

/// The catalog of a user who sees both [`FIELDS`], of type `text`.
pub(super) fn both() -> MadeCatalog {
    catalog("both", &FIELDS.map(|field| (field, "text")))
}

/// A search over the model `a` and a publication.
pub(super) struct Search<'a> {
    model: ActiveModel,
    publication: AdoptedPublication,
    catalog: &'a MadeCatalog,
}

impl<'a> Search<'a> {
    pub(super) fn over(publication_digit: char, catalog: &'a MadeCatalog) -> Self {
        Self {
            model: model('a'),
            publication: publication(publication_digit),
            catalog,
        }
    }

    pub(super) fn scope(&self) -> ValueSearchScope<'_> {
        ValueSearchScope {
            model: &self.model,
            publication: &self.publication,
            catalog: self.catalog,
        }
    }

    /// The cost of the search, the fields read and those known to be too large.
    pub(super) fn covers(&self, fields: &ValueFields) -> (usize, Vec<String>, Vec<String>) {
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

    pub(super) fn read(&self, fields: &ValueFields) -> Vec<String> {
        self.covers(fields).1
    }
}

fn position() -> RecordPosition {
    RecordPosition {
        chain_id: "accipiter-0/test".to_owned(),
        seq: std::num::NonZeroU64::MIN,
        hash: format!("sha256:{}", "0".repeat(64)),
        recorded_at: UtcTimestamp::from_unix_nanoseconds(0),
    }
}
