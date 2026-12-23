//! The test implementations the discover functions call: a description, the relations of the
//! datasets, the question of "values of a field" and the freshness.

use std::sync::{Arc, Mutex};

use accipiter_contracts::documents::request::RequestForm;
use accipiter_core::DiscoverComponents;
use accipiter_ports::{
    ActiveModel, CatalogDocuments, CompilerDocument, DatasetFreshness, DatasetFreshnesses,
    DatasetSources, DescribeAnswer, DescribeFailure, DescribeRequest, DescribedModel,
    DiscoverSettings, FreshnessStatus, ModelDescriber, ModelDescription, ModelSources, PortFuture,
    PublicationManifest, UtcTimestamp, ValuesAsked, ValuesQuestions, ValuesRefusal,
};
use serde_json::json;

/// The document of every description.
pub const DESCRIPTION: &[u8] = b"the description of alice";
/// The most values a test configures.
pub const VALUES_MAX: u32 = 40;

/// What the discover functions call, and what each received.
pub struct TestDiscover {
    pub failure: Mutex<Option<DescribeFailure>>,
    pub unreadable: Mutex<bool>,
    /// The models described, by version, with the subject that asked.
    pub described: Mutex<Vec<(String, String)>>,
    pub values_refusal: Mutex<Option<ValuesRefusal>>,
    pub values_asked: Mutex<Vec<ValuesAsked>>,
    /// The instants freshness was computed at, and how many tables the manifest had.
    pub freshness_asked: Mutex<Vec<(UtcTimestamp, usize)>>,
}

impl Default for TestDiscover {
    fn default() -> Self {
        Self {
            failure: Mutex::default(),
            unreadable: Mutex::default(),
            described: Mutex::default(),
            values_refusal: Mutex::default(),
            values_asked: Mutex::default(),
            freshness_asked: Mutex::default(),
        }
    }
}

impl TestDiscover {
    pub fn components(self: &Arc<Self>) -> DiscoverComponents {
        DiscoverComponents {
            describer: self.clone(),
            sources: self.clone(),
            values: self.clone(),
            freshness: self.clone(),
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
        request: DescribeRequest<'a>,
    ) -> PortFuture<'a, Result<DescribeAnswer, DescribeFailure>> {
        let DescribedModel::Read(model) = request.model else {
            panic!("the pinned model is already read");
        };
        let asked = (
            model.version().as_str().to_owned(),
            request.identity.menura_subject(),
        );
        self.described.lock().unwrap().push(asked);
        let answer = match self.failure.lock().unwrap().clone() {
            Some(failure) => Err(failure),
            None if *self.unreadable.lock().unwrap() => Ok(DescribeAnswer::Unreadable),
            None => Ok(DescribeAnswer::Described(ModelDescription {
                model_hash: "a".repeat(64),
                security_fingerprint: "b".repeat(64),
                document: CompilerDocument::new(DESCRIPTION.to_vec()),
            })),
        };
        Box::pin(async move { answer })
    }
}

impl ModelSources for TestDiscover {
    fn sources(
        &self,
        _model: &ActiveModel,
        _catalog: &CatalogDocuments,
    ) -> Option<Vec<DatasetSources>> {
        Some(vec![DatasetSources {
            dataset: "SALES".to_owned(),
            sources: vec!["sales.orders".to_owned()],
        }])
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
