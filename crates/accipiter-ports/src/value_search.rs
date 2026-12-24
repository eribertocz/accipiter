//! What the core asks of the component of the catalog to search by value (DIS-9): which lists of
//! values a search reads, how its text is compared and which fields have too many values.

use std::sync::Arc;

use accipiter_contracts::discover::DiscoverRejection;
use accipiter_contracts::documents::request::RequestForm;

use crate::{ActiveModel, AdoptedPublication, PortFuture, UserCatalog};

/// What a search by value is pinned to, and the catalog of its user there.
#[derive(Clone, Copy)]
pub struct ValueSearchScope<'a> {
    /// The model.
    pub model: &'a ActiveModel,
    /// The publication.
    pub publication: &'a AdoptedPublication,
    /// The catalog of the user.
    pub catalog: &'a dyn UserCatalog,
}

/// A field of the catalog of a user, as a search by value sees it (DIS-9.2a).
#[derive(Debug, Clone, PartialEq)]
pub enum FieldValueList {
    /// Its logical type is `text`: it has a list of values.
    Text {
        /// The reference of its dataset.
        dataset: String,
        /// The question whose rows are its values, with the null among them.
        question: RequestForm,
    },
    /// It has another type, so it is never searched.
    OtherType,
}

/// One field that a search by value covers.
#[derive(Debug, Clone, PartialEq)]
pub enum SearchedField {
    /// Its list is read.
    Read {
        /// Its reference.
        reference: String,
        /// The reference of its dataset.
        dataset: String,
        /// The question whose rows are its values.
        question: RequestForm,
    },
    /// It is known to have too many values, so its list is not read again (DIS-9.3).
    TooLarge {
        /// Its reference.
        reference: String,
    },
}

/// The fields that one search covers.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct SearchedFields {
    /// How many declared fields are in the catalog of the user, whether they are read or not:
    /// what the search costs besides its own request (DIS-9.1a).
    pub cost: usize,
    /// Those that are searched, in the order of the configuration (DIS-9.4a).
    pub fields: Vec<SearchedField>,
}

/// The text of a search by value, compared with the values (DIS-9.4b).
pub trait SearchedValue: Send + Sync {
    /// Whether `value` contains the text, as DIS-4.2a compares them.
    fn matches(&self, value: &str) -> bool;
}

/// The fields searchable by value (DIS-9.1 to DIS-9.3).
pub trait ValueSearches: Send + Sync {
    /// Checks `text`, before anything is pinned (DIS-3.1c, DIS-4.5, DIS-9.4a).
    ///
    /// # Errors
    ///
    /// The [`DiscoverRejection`] of a text that is too long or too short.
    fn text(&self, text: &str) -> Result<Arc<dyn SearchedValue>, DiscoverRejection>;

    /// The fields a search over `scope` covers, checked against its model and its publication
    /// (DIS-9.2a).
    fn fields<'a>(&'a self, scope: &'a ValueSearchScope<'a>) -> PortFuture<'a, SearchedFields>;

    /// Whether a list of `values` values, without the null, of the field `reference` over
    /// `scope` is searched. A field with more than the maximum is remembered, and its alarm
    /// opens (DIS-9.3).
    fn admits(&self, scope: &ValueSearchScope<'_>, reference: &str, values: usize) -> bool;
}
