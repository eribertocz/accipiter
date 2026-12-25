//! The test implementations the discover functions call: those of the catalog, a question for one
//! field, the freshness of one dataset with every member and of one without any, and an
//! explanation.

use std::future::ready;
use std::num::NonZeroU64;
use std::sync::{Arc, Mutex};

use accipiter_contracts::common::Door;
use accipiter_contracts::discover::DiscoverRejection;
use accipiter_contracts::documents::request::RequestForm;
use accipiter_core::interfaces::{
    ActiveModel, CatalogDocuments, CompileFailure, CompileRequest, CompilerDocument,
    DatasetFreshness, DatasetFreshnesses, DatasetSources, DiscoverSettings, Explainer,
    FreshnessStatus, Installation, ModelSources, PortFuture, PublicationManifest, SearchedFields,
    SearchedValue, ValueSearchScope, ValueSearches, ValuesAsked, ValuesQuestions, ValuesRefusal,
};
use accipiter_core::{DiscoverComponents, UtcTimestamp};
use serde_json::json;

use super::TestCatalogs;

/// The one field of the catalog.
pub const DESCRIBED_FIELD: &str = "ZONES.NAME";
/// The document of every explanation, with a member order no writer of Accipiter gives.
pub const EXPLANATION: &str = r#"{"z": 1, "a": [2]}"#;
/// `discover.values_max`.
pub const VALUES_MAX: u32 = 1_000;

/// What the discover functions call.
#[derive(Default)]
pub struct TestDiscover {
    pub catalogs: Arc<TestCatalogs>,
    pub values_asked: Mutex<Vec<ValuesAsked>>,
    pub explained: Mutex<Vec<RequestForm>>,
}

impl TestDiscover {
    pub fn components(self: &Arc<Self>) -> DiscoverComponents {
        DiscoverComponents {
            describer: self.catalogs.clone(),
            catalogs: self.catalogs.clone(),
            sources: self.clone(),
            value_searches: self.clone(),
            values: self.clone(),
            freshness: self.clone(),
            explainer: self.clone(),
            installation: Installation {
                doors: vec![Door::Api],
                menura_version: "1.6.2".to_owned(),
                limits: json!({"screen": {"max_rows": 1_000}})
                    .as_object()
                    .unwrap()
                    .clone(),
                client_time_zone_allowed: false,
                max_session_seconds: NonZeroU64::new(3_600).unwrap(),
            },
            settings: DiscoverSettings {
                values_max: VALUES_MAX,
                ..DiscoverSettings::default()
            },
        }
    }
}

impl ModelSources for TestDiscover {
    fn sources<'a>(
        &'a self,
        _model: &'a ActiveModel,
        _catalog: &'a CatalogDocuments,
    ) -> PortFuture<'a, Option<Arc<[DatasetSources]>>> {
        Box::pin(ready(Some(Arc::default())))
    }
}

impl ValuesQuestions for TestDiscover {
    fn question(
        &self,
        _description: &[u8],
        asked: &ValuesAsked,
    ) -> Result<RequestForm, ValuesRefusal> {
        self.values_asked.lock().unwrap().push(asked.clone());
        if asked.field != DESCRIBED_FIELD {
            return Err(ValuesRefusal::NotFound);
        }
        let question = json!({"dimensions": [asked.field]});
        Ok(RequestForm::Query(question.as_object().unwrap().clone()))
    }
}

impl DatasetFreshnesses for TestDiscover {
    fn freshness(
        &self,
        _description: &[u8],
        _sources: &[DatasetSources],
        _manifest: &PublicationManifest,
        _now: UtcTimestamp,
    ) -> Option<Vec<DatasetFreshness>> {
        let known = DatasetFreshness {
            dataset: "ZONES".to_owned(),
            data_as_of: Some("2026-11-29T11:58:00.000Z".to_owned()),
            target_seconds: Some(3_600),
            age_seconds: Some(120),
            meets_target: Some(true),
            status: FreshnessStatus::Healthy,
        };
        let unknown = DatasetFreshness {
            dataset: "READINGS_LIVE".to_owned(),
            data_as_of: None,
            target_seconds: None,
            age_seconds: None,
            meets_target: None,
            status: FreshnessStatus::Unknown,
        };
        Some(vec![known, unknown])
    }
}

impl Explainer for TestDiscover {
    fn explain<'a>(
        &'a self,
        request: &'a CompileRequest<'a>,
    ) -> PortFuture<'a, Result<CompilerDocument, CompileFailure>> {
        self.explained
            .lock()
            .unwrap()
            .push(request.question.clone());
        let explanation = CompilerDocument::new(EXPLANATION.as_bytes().to_vec());
        Box::pin(ready(Ok(explanation)))
    }
}

/// Refuses the text `-`, as one without words, and one of more than 200 bytes, as too long.
pub fn check_text(text: &str) -> Result<(), DiscoverRejection> {
    match text {
        "-" => Err(DiscoverRejection::on("text")),
        long if long.len() > 200 => Err(DiscoverRejection::SearchTooLong),
        _ => Ok(()),
    }
}

/// Covers no field, and accepts the texts of [`check_text`].
impl ValueSearches for TestDiscover {
    fn text(&self, text: &str) -> Result<Arc<dyn SearchedValue>, DiscoverRejection> {
        check_text(text)?;
        Ok(Arc::new(Nothing))
    }

    fn fields<'a>(&'a self, _scope: &'a ValueSearchScope<'a>) -> PortFuture<'a, SearchedFields> {
        Box::pin(ready(SearchedFields::default()))
    }

    fn admits(&self, _scope: &ValueSearchScope<'_>, _reference: &str, _values: usize) -> bool {
        true
    }
}

/// A text no value contains.
struct Nothing;

impl SearchedValue for Nothing {
    fn matches(&self, _value: &str) -> bool {
        false
    }
}
