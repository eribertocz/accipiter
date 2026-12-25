//! The test implementations the discover functions call: those of the catalog, the relations of the
//! datasets, the question of "values of a field" and the freshness.

use std::future::ready;
use std::num::NonZeroU64;
use std::sync::{Arc, Mutex};

use accipiter_contracts::common::Door;
use accipiter_contracts::documents::request::RequestForm;
use accipiter_core::DiscoverComponents;
use accipiter_ports::{
    ActiveModel, CatalogDocuments, CompileFailure, CompileRequest, CompilerDocument,
    DatasetFreshness, DatasetFreshnesses, DatasetSources, DiscoverSettings, Explainer,
    FreshnessStatus, Installation, ModelSources, PortFuture, PublicationManifest, UtcTimestamp,
    ValuesAsked, ValuesQuestions, ValuesRefusal,
};
use serde_json::json;

use super::catalog::{DESCRIPTION, TestCatalogs, TestDescriber};
use super::value_search::TestValueSearches;

/// The document of every explanation.
pub const EXPLANATION: &[u8] = b"the explanation of alice";
/// The most values a test configures.
pub const VALUES_MAX: u32 = 40;
/// The most matches of an answer of the search by value.
pub const MATCHES_MAX: u32 = 3;

/// What the discover functions call, and what each received.
#[derive(Default)]
pub struct TestDiscover {
    pub describer: Arc<TestDescriber>,
    pub catalogs: Arc<TestCatalogs>,
    pub value_searches: Arc<TestValueSearches>,
    pub values_refusal: Mutex<Option<ValuesRefusal>>,
    pub values_asked: Mutex<Vec<ValuesAsked>>,
    /// The instants freshness was computed at, and how many tables the manifest had.
    pub freshness_asked: Mutex<Vec<(UtcTimestamp, usize)>>,
    pub explain_failure: Mutex<Option<CompileFailure>>,
    /// The questions explained, with the version of their model, their time zone and who asked.
    pub explained: Mutex<Vec<(RequestForm, String, String, String)>>,
}

impl TestDiscover {
    pub fn components(self: &Arc<Self>) -> DiscoverComponents {
        DiscoverComponents {
            describer: self.describer.clone(),
            catalogs: self.catalogs.clone(),
            sources: self.clone(),
            value_searches: self.value_searches.clone(),
            values: self.clone(),
            freshness: self.clone(),
            explainer: self.clone(),
            installation: Installation {
                doors: vec![Door::Api],
                menura_version: "1.6.2".to_owned(),
                limits: json!({
                    "screen": {"max_rows": 1_000},
                    "external": {"max_rows": 500},
                })
                .as_object()
                .unwrap()
                .clone(),
                client_time_zone_allowed: true,
                max_session_seconds: NonZeroU64::new(3_600).unwrap(),
            },
            settings: DiscoverSettings {
                values_max: VALUES_MAX,
                value_search_max_matches: MATCHES_MAX,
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
        let sources = DatasetSources {
            dataset: "SALES".to_owned(),
            sources: vec!["sales.orders".to_owned()],
        };
        Box::pin(ready(Some(Arc::from([sources]))))
    }
}

impl ValuesQuestions for TestDiscover {
    fn question(
        &self,
        description: &[u8],
        asked: &ValuesAsked,
    ) -> Result<RequestForm, ValuesRefusal> {
        assert_eq!(description, DESCRIPTION);
        self.values_asked.lock().unwrap().push(asked.clone());
        match *self.values_refusal.lock().unwrap() {
            Some(refusal) => Err(refusal),
            None => Ok(RequestForm::Query(
                json!({"dimensions": [asked.field]})
                    .as_object()
                    .unwrap()
                    .clone(),
            )),
        }
    }
}

impl DatasetFreshnesses for TestDiscover {
    fn freshness(
        &self,
        description: &[u8],
        sources: &[DatasetSources],
        manifest: &PublicationManifest,
        now: UtcTimestamp,
    ) -> Option<Vec<DatasetFreshness>> {
        let asked = (now, manifest.tables.len());
        self.freshness_asked.lock().unwrap().push(asked);
        (description == DESCRIPTION).then(|| {
            sources
                .iter()
                .map(|entry| DatasetFreshness {
                    dataset: entry.dataset.clone(),
                    data_as_of: None,
                    target_seconds: None,
                    age_seconds: None,
                    meets_target: None,
                    status: FreshnessStatus::Unknown,
                })
                .collect()
        })
    }
}

impl Explainer for TestDiscover {
    fn explain<'a>(
        &'a self,
        request: &'a CompileRequest<'a>,
    ) -> PortFuture<'a, Result<CompilerDocument, CompileFailure>> {
        self.explained.lock().unwrap().push((
            request.question.clone(),
            request.model.version().as_str().to_owned(),
            request.time_zone.to_owned(),
            request.identity.menura_subject(),
        ));
        let failure = self.explain_failure.lock().unwrap().clone();
        Box::pin(ready(match failure {
            Some(failure) => Err(failure),
            None => Ok(CompilerDocument::new(EXPLANATION.to_vec())),
        }))
    }
}
