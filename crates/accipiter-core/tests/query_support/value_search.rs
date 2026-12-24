//! The test implementation of the fields searched by value: a test chooses which lists a search
//! reads and what it costs.

use std::future::ready;
use std::sync::{Arc, Mutex};

use accipiter_contracts::discover::DiscoverRejection;
use accipiter_contracts::documents::request::RequestForm;
use accipiter_ports::{
    PortFuture, SearchedField, SearchedFields, SearchedValue, ValueSearchScope, ValueSearches,
};
use serde_json::json;

/// The most values of a field that is searched.
pub const DISTINCT_MAX: usize = 4;

/// Covers the fields a test sets, and notes what each search says of them.
#[derive(Default)]
pub struct TestValueSearches {
    pub covered: Mutex<SearchedFields>,
    /// The model and the publication of each search, by their identifiers.
    pub scopes: Mutex<Vec<(String, String)>>,
    /// The fields whose size was asked about, with how many values each had.
    pub sizes: Mutex<Vec<(String, usize)>>,
}

/// The field `reference`, whose list is read.
pub fn read(reference: &str) -> SearchedField {
    let question = json!({ "dimensions": [reference] });
    SearchedField::Read {
        reference: reference.to_owned(),
        dataset: reference.split_once('.').unwrap().0.to_owned(),
        question: RequestForm::Query(question.as_object().unwrap().clone()),
    }
}

impl TestValueSearches {
    /// Covers `fields`, with one declared field of the catalog for each.
    pub fn cover(&self, fields: Vec<SearchedField>) {
        let cost = fields.len();
        *self.covered.lock().unwrap() = SearchedFields { cost, fields };
    }
}

/// Matches the values that contain the text, byte for byte.
struct Text(String);

impl SearchedValue for Text {
    fn matches(&self, value: &str) -> bool {
        value.contains(&self.0)
    }
}

impl ValueSearches for TestValueSearches {
    /// Refuses a text of one character.
    fn text(&self, text: &str) -> Result<Arc<dyn SearchedValue>, DiscoverRejection> {
        if text.len() < 2 {
            let location = "/text".to_owned();
            return Err(DiscoverRejection::Invalid { location });
        }
        Ok(Arc::new(Text(text.to_owned())))
    }

    fn fields<'a>(&'a self, scope: &'a ValueSearchScope<'a>) -> PortFuture<'a, SearchedFields> {
        let model = scope.model.version().as_str().to_owned();
        let manifest_id = scope.publication.manifest_id().as_str().to_owned();
        self.scopes.lock().unwrap().push((model, manifest_id));
        Box::pin(ready(self.covered.lock().unwrap().clone()))
    }

    fn admits(&self, _scope: &ValueSearchScope<'_>, reference: &str, values: usize) -> bool {
        let size = (reference.to_owned(), values);
        self.sizes.lock().unwrap().push(size);
        values <= DISTINCT_MAX
    }
}
