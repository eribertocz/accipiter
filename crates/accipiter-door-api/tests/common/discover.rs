//! The test implementations the discover functions call: a catalog of one field, the freshness of
//! one dataset with every member and of one without any, and an explanation.

use std::num::NonZeroU64;
use std::sync::{Arc, Mutex};

use accipiter_contracts::common::Door;
use accipiter_contracts::documents::request::RequestForm;
use accipiter_core::interfaces::{
    ActiveModel, CatalogDocuments, CompileFailure, CompileRequest, CompilerDocument,
    DatasetFreshness, DatasetFreshnesses, DatasetSources, DescribeAnswer, DescribeFailure,
    DescribeRequest, DiscoverSettings, Explainer, FreshnessStatus, Installation, ModelDescriber,
    ModelDescription, ModelSources, PortFuture, PublicationManifest, ValuesAsked, ValuesQuestions,
    ValuesRefusal,
};
use accipiter_core::{DiscoverComponents, UtcTimestamp};
use serde_json::json;

/// The one field of the catalog.
pub const DESCRIBED_FIELD: &str = "ZONES.NAME";
/// The document of every explanation, with a member order no writer of Accipiter gives.
pub const EXPLANATION: &str = r#"{"z": 1, "a": [2]}"#;
/// `discover.values_max`.
pub const VALUES_MAX: u32 = 1_000;

/// What the discover functions call.
#[derive(Default)]
pub struct TestDiscover {
    pub values_asked: Mutex<Vec<ValuesAsked>>,
    pub explained: Mutex<Vec<RequestForm>>,
}

impl TestDiscover {
    pub fn components(self: &Arc<Self>) -> DiscoverComponents {
        DiscoverComponents {
            describer: self.clone(),
            sources: self.clone(),
            values: self.clone(),
            freshness: self.clone(),
            explainer: self.clone(),
            installation: Installation {
                doors: vec![Door::Api],
                menura_version: "1.6.2".to_owned(),
                limits: json!({"max_rows": 1_000}).as_object().unwrap().clone(),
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

impl ModelDescriber for TestDiscover {
    fn describe<'a>(
        &'a self,
        _request: DescribeRequest<'a>,
    ) -> PortFuture<'a, Result<DescribeAnswer, DescribeFailure>> {
        let described = DescribeAnswer::Described(ModelDescription {
            model_hash: "a".repeat(64),
            security_fingerprint: "b".repeat(64),
            document: CompilerDocument::new(b"{}".to_vec()),
        });
        Box::pin(async move { Ok(described) })
    }
}

impl ModelSources for TestDiscover {
    fn sources(
        &self,
        _model: &ActiveModel,
        _catalog: &CatalogDocuments,
    ) -> Option<Vec<DatasetSources>> {
        Some(Vec::new())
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
    fn explain(&self, request: &CompileRequest<'_>) -> Result<CompilerDocument, CompileFailure> {
        self.explained
            .lock()
            .unwrap()
            .push(request.question.clone());
        Ok(CompilerDocument::new(EXPLANATION.as_bytes().to_vec()))
    }
}
