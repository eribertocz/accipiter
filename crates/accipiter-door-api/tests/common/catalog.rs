//! Test implementation of what the discover functions read: a catalog of the one metric
//! `ENERGY`, whose language repeats what `Accept-Language` says and whose only valid cursor is
//! `next`.

use std::sync::{Arc, Mutex};

use accipiter_contracts::discover::{
    CatalogChange, CombinableAnswer, CombinableBody, DiscoverRejection, Element, ElementAnswer,
    ElementBody, ElementKind, Place, SearchAnswer, SearchBody, SearchMatch,
};
use accipiter_contracts::documents::catalog::{Catalog, CatalogContract, Described, Metric};
use accipiter_contracts::{CatalogVersion, NonEmptyText};
use accipiter_core::interfaces::{
    CatalogKey, CatalogOutcome, CatalogPage, CatalogPageRequest, CatalogRefusal, CatalogSearch,
    Catalogs, CompilerDocument, DescribeAnswer, DescribeFailure, DescribeRequest, FieldValueList,
    ModelDescriber, ModelDescription, PortFuture, UserCatalog,
};
use serde_json::Map;

/// The version of the catalog.
pub const TEST_CATALOG_VERSION: &str =
    "acc-cat1:abababababababababababababababababababababababababababababababab";

/// What the catalog was asked: the languages and, for a page, its request.
type Asked = (Option<String>, Option<CatalogPageRequest>);

/// The describer and the catalogs of the test door.
#[derive(Default)]
pub struct TestCatalogs {
    asked: Arc<Mutex<Vec<Asked>>>,
}

impl TestCatalogs {
    pub fn asked(&self) -> Vec<Asked> {
        self.asked.lock().unwrap().clone()
    }
}

impl ModelDescriber for TestCatalogs {
    fn describe<'a>(
        &'a self,
        _request: DescribeRequest<'a>,
    ) -> PortFuture<'a, Result<DescribeAnswer, DescribeFailure>> {
        let description = ModelDescription {
            model_hash: "m".to_owned(),
            security_fingerprint: "s".to_owned(),
            document: CompilerDocument::new(b"{}".to_vec()),
        };
        Box::pin(async move { Ok(DescribeAnswer::Described(description)) })
    }
}

impl Catalogs for TestCatalogs {
    fn catalog<'a>(
        &'a self,
        key: CatalogKey<'a>,
        _describe: PortFuture<'a, Result<DescribeAnswer, DescribeFailure>>,
    ) -> PortFuture<'a, CatalogOutcome> {
        let catalog = Arc::new(TestCatalog {
            model: text(key.version.as_str()),
            version: TEST_CATALOG_VERSION.to_owned().try_into().unwrap(),
            asked: Arc::clone(&self.asked),
        });
        Box::pin(async move { Ok(Some(catalog as _)) })
    }

    fn changes(
        &self,
        _previous: &ModelDescription,
        _current: &ModelDescription,
    ) -> Option<Vec<CatalogChange>> {
        Some(Vec::new())
    }

    /// Refuses the text `-`, one of more than 200 bytes, and the limit 0.
    fn check_search(&self, body: &SearchBody) -> Result<CatalogSearch, DiscoverRejection> {
        super::discover::check_text(&body.text)?;
        if body.limit == Some(0) {
            return Err(DiscoverRejection::on("limit"));
        }
        Ok(CatalogSearch {
            text: body.text.clone(),
            words: vec![body.text.clone()],
            limit: 50,
            cursor: body.cursor.clone(),
        })
    }
}

struct TestCatalog {
    model: NonEmptyText,
    version: CatalogVersion,
    asked: Arc<Mutex<Vec<Asked>>>,
}

fn text(text: &str) -> NonEmptyText {
    NonEmptyText::try_from(text.to_owned()).unwrap()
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

impl TestCatalog {
    /// Notes what is asked, and gives the language of the answer.
    fn language(&self, languages: Option<&str>, page: Option<&CatalogPageRequest>) -> NonEmptyText {
        let asked = (languages.map(str::to_owned), page.cloned());
        self.asked.lock().unwrap().push(asked);
        text(languages.unwrap_or("und"))
    }
}

impl UserCatalog for TestCatalog {
    fn page(
        &self,
        languages: Option<&str>,
        request: &CatalogPageRequest,
    ) -> Result<CatalogPage, CatalogRefusal> {
        let language = self.language(languages, Some(request));
        if request
            .cursor
            .as_deref()
            .is_some_and(|cursor| cursor != "next")
        {
            return Err(CatalogRefusal::CursorInvalid);
        }
        if request.known.hold(&self.version) {
            let catalog_version = self.version.clone();
            return Ok(CatalogPage::NotModified {
                catalog_version,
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
        let language = self.language(languages, None);
        if body.reference.as_str() != "ENERGY" {
            return Err(CatalogRefusal::NotFound { location: None });
        }
        Ok(ElementAnswer {
            catalog_version: self.version.clone(),
            model: self.model.clone(),
            language,
            kind: body.kind,
            element: Element::Metric(energy()),
        })
    }

    fn combinable(
        &self,
        languages: Option<&str>,
        _body: &CombinableBody,
    ) -> Result<CombinableAnswer, CatalogRefusal> {
        Ok(CombinableAnswer {
            catalog_version: self.version.clone(),
            model: self.model.clone(),
            language: self.language(languages, None),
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
        let language = self.language(languages, None);
        if search.cursor.is_some() {
            return Err(CatalogRefusal::CursorInvalid);
        }
        Ok(SearchAnswer {
            catalog_version: self.version.clone(),
            model: self.model.clone(),
            language,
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
