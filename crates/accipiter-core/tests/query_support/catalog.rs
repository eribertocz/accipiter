//! Test implementations of what the discover functions read: a describer whose answer for each
//! model version a test chooses, and catalogs that hold the elements a test names. Both count
//! what is asked of them.

use std::collections::BTreeMap;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::ThreadId;

use accipiter_contracts::discover::{
    CatalogChange, ChangeKind, CombinableAnswer, CombinableBody, DiscoverRejection, Element,
    ElementAnswer, ElementBody, ElementKind, Place, SearchAnswer, SearchBody, SearchMatch,
};
use accipiter_contracts::documents::catalog::{Catalog, CatalogContract, Described, Metric};
use accipiter_contracts::{CatalogVersion, NonEmptyText};
use accipiter_ports::{
    CatalogKey, CatalogOutcome, CatalogPage, CatalogPageRequest, CatalogRefusal, CatalogSearch,
    Catalogs, CompilerDocument, DescribeAnswer, DescribeFailure, DescribeRequest, DescribedModel,
    FieldValueList, ModelDescriber, ModelDescription, PortFuture, UserCatalog,
};
use serde_json::Map;

/// The document of every description.
pub const DESCRIPTION: &[u8] = b"the description of alice";

/// The description of the model whose versions repeat `digit`.
pub fn description(digit: char) -> ModelDescription {
    ModelDescription {
        model_hash: digit.to_string(),
        security_fingerprint: "s".to_owned(),
        document: CompilerDocument::new(DESCRIPTION.to_vec()),
    }
}

/// Describes every model as [`description`] does, but those a test gives another answer.
#[derive(Default)]
pub struct TestDescriber {
    pub answers: Mutex<BTreeMap<char, Result<DescribeAnswer, DescribeFailure>>>,
    /// Each call: the first digit of the version, and whether it is read from the registry.
    pub calls: Mutex<Vec<(char, bool)>>,
    /// Who asked in each call.
    pub subjects: Mutex<Vec<String>>,
}

impl TestDescriber {
    pub fn answer(&self, digit: char, answer: Result<DescribeAnswer, DescribeFailure>) {
        self.answers.lock().unwrap().insert(digit, answer);
    }

    pub fn calls(&self) -> Vec<(char, bool)> {
        self.calls.lock().unwrap().clone()
    }
}

impl ModelDescriber for TestDescriber {
    fn describe<'a>(
        &'a self,
        request: DescribeRequest<'a>,
    ) -> PortFuture<'a, Result<DescribeAnswer, DescribeFailure>> {
        let (version, stored) = match request.model {
            DescribedModel::Read(model) => (model.version(), false),
            DescribedModel::Stored(version) => (version, true),
        };
        let digit = version.as_str().chars().next().unwrap();
        self.calls.lock().unwrap().push((digit, stored));
        let subject = request.identity.menura_subject();
        self.subjects.lock().unwrap().push(subject);
        let answer = self.answers.lock().unwrap().get(&digit).cloned();
        let described = || Ok(DescribeAnswer::Described(description(digit)));
        let answer = answer.unwrap_or_else(described);
        Box::pin(async move { answer })
    }
}

fn text(text: &str) -> NonEmptyText {
    NonEmptyText::try_from(text.to_owned()).unwrap()
}

/// A catalog whose only element is the metric `ENERGY`, and whose only valid cursor is `next`.
/// `language` repeats the languages asked for.
pub struct TestCatalog {
    model: NonEmptyText,
    version: CatalogVersion,
    lookups: Arc<AtomicUsize>,
    searched_on: Arc<Mutex<Vec<ThreadId>>>,
}

fn energy() -> Metric {
    Metric {
        described: Described {
            reference: text("ENERGY"),
            id: None,
            label: None,
            description: None,
            language: None,
            ai_context: None,
            business: None,
        },
        logical_type: None,
        personal: None,
        kind: None,
        reachable_datasets: None,
        additional: Map::new(),
    }
}

impl UserCatalog for TestCatalog {
    fn page(
        &self,
        languages: Option<&str>,
        request: &CatalogPageRequest,
    ) -> Result<CatalogPage, CatalogRefusal> {
        if request
            .cursor
            .as_deref()
            .is_some_and(|cursor| cursor != "next")
        {
            return Err(CatalogRefusal::CursorInvalid);
        }
        let language = text(languages.unwrap_or("und"));
        if request.known.hold(&self.version) {
            return Ok(CatalogPage::NotModified {
                catalog_version: self.version.clone(),
                language,
            });
        }
        Ok(CatalogPage::Page(Box::new(Catalog {
            contract: CatalogContract,
            contract_version: Catalog::written_version(),
            catalog_version: self.version.clone(),
            model: self.model.clone(),
            language,
            datasets: Vec::new(),
            metrics: vec![energy()],
            next_cursor: None,
            additional: Map::new(),
        })))
    }

    fn element(
        &self,
        languages: Option<&str>,
        body: &ElementBody,
    ) -> Result<ElementAnswer, CatalogRefusal> {
        self.lookups.fetch_add(1, Ordering::SeqCst);
        if body.reference.as_str() != "ENERGY" {
            return Err(CatalogRefusal::NotFound { location: None });
        }
        Ok(ElementAnswer {
            catalog_version: self.version.clone(),
            model: self.model.clone(),
            language: text(languages.unwrap_or("und")),
            kind: body.kind,
            element: Element::Metric(energy()),
        })
    }

    fn combinable(
        &self,
        languages: Option<&str>,
        body: &CombinableBody,
    ) -> Result<CombinableAnswer, CatalogRefusal> {
        self.lookups.fetch_add(1, Ordering::SeqCst);
        let mut metrics = body.metrics().iter();
        if let Some(index) = metrics.position(|metric| metric.as_str() != "ENERGY") {
            let location = Some(CombinableBody::location(index));
            return Err(CatalogRefusal::NotFound { location });
        }
        Ok(CombinableAnswer {
            catalog_version: self.version.clone(),
            model: self.model.clone(),
            language: text(languages.unwrap_or("und")),
            datasets: Vec::new(),
            ambiguous_paths: Vec::new(),
            more_ambiguous_paths: false,
        })
    }

    /// Finds `ENERGY` for any words.
    fn search(
        &self,
        languages: Option<&str>,
        search: &CatalogSearch,
    ) -> Result<SearchAnswer, CatalogRefusal> {
        self.lookups.fetch_add(1, Ordering::SeqCst);
        let thread = std::thread::current().id();
        self.searched_on.lock().unwrap().push(thread);
        if search.cursor.is_some() {
            return Err(CatalogRefusal::CursorInvalid);
        }
        Ok(SearchAnswer {
            catalog_version: self.version.clone(),
            model: self.model.clone(),
            language: text(languages.unwrap_or("und")),
            matches: vec![SearchMatch {
                kind: ElementKind::Metric,
                reference: text("ENERGY"),
                id: None,
                label: None,
                description: None,
                matched_in: Place::Name,
            }],
            next_cursor: None,
        })
    }

    fn value_list(&self, _reference: &str, _limit: u32) -> Option<FieldValueList> {
        None
    }

    fn permissions(&self) -> &'static str {
        "of alice"
    }
}

/// Keeps the last catalog made for each version. The news between two different models are one
/// changed metric.
#[derive(Default)]
pub struct TestCatalogs {
    held: Mutex<BTreeMap<String, Arc<TestCatalog>>>,
    /// How many catalogs were made.
    pub made: AtomicUsize,
    /// How many references were looked up.
    pub lookups: Arc<AtomicUsize>,
    /// The thread of each search.
    pub searched_on: Arc<Mutex<Vec<ThreadId>>>,
    /// The two descriptions of each comparison, by their `model_hash`.
    pub compared: Mutex<Vec<(String, String)>>,
}

impl Catalogs for TestCatalogs {
    fn catalog<'a>(
        &'a self,
        key: CatalogKey<'a>,
        describe: PortFuture<'a, Result<DescribeAnswer, DescribeFailure>>,
    ) -> PortFuture<'a, CatalogOutcome> {
        Box::pin(async move {
            let version = key.version.as_str();
            if let Some(kept) = self.held.lock().unwrap().get(version).cloned() {
                return Ok(Some(kept as _));
            }
            if describe.await? == DescribeAnswer::Unreadable {
                return Ok(None);
            }
            self.made.fetch_add(1, Ordering::SeqCst);
            let catalog = Arc::new(TestCatalog {
                model: text(version),
                version: format!("acc-cat1:{version}").try_into().unwrap(),
                lookups: Arc::clone(&self.lookups),
                searched_on: Arc::clone(&self.searched_on),
            });
            let mut held = self.held.lock().unwrap();
            held.insert(version.to_owned(), Arc::clone(&catalog));
            Ok(Some(catalog as _))
        })
    }

    fn changes(
        &self,
        previous: &ModelDescription,
        current: &ModelDescription,
    ) -> Option<Vec<CatalogChange>> {
        let compared = (previous.model_hash.clone(), current.model_hash.clone());
        self.compared.lock().unwrap().push(compared);
        Some(vec![CatalogChange {
            kind: ElementKind::Metric,
            reference: text("ENERGY"),
            change: ChangeKind::Changed,
            previous_reference: None,
        }])
    }

    /// Refuses a text of more than 200 characters.
    fn check_search(&self, body: &SearchBody) -> Result<CatalogSearch, DiscoverRejection> {
        if body.text.chars().count() > 200 {
            return Err(DiscoverRejection::SearchTooLong);
        }
        Ok(CatalogSearch {
            text: body.text.clone(),
            words: vec![body.text.clone()],
            limit: 50,
            cursor: body.cursor.clone(),
        })
    }
}
