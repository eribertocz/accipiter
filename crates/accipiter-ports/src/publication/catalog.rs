//! The catalog documents of a publication, as Menura receives them.

use std::fmt;
use std::sync::Arc;

use super::PersonalColumns;

/// The catalog schema and catalog state documents a manifest names (MG-REQ-0245.4), as read
/// from the Mergus catalog: the bytes Menura receives (ENG-2.5). With them go the personal columns
/// of the same manifest, which mark the elements of a model read against them (AUD-4.5).
#[derive(Clone, PartialEq, Eq)]
pub struct CatalogDocuments {
    schema: Vec<u8>,
    state: Vec<u8>,
    personal_columns: Option<Arc<PersonalColumns>>,
}

impl CatalogDocuments {
    /// The catalog schema document `schema` and the catalog state document `state`.
    #[must_use]
    pub const fn new(schema: Vec<u8>, state: Vec<u8>) -> Self {
        Self {
            schema,
            state,
            personal_columns: None,
        }
    }

    /// The same documents, with the personal columns their manifest declares (MG-REQ-1037).
    #[must_use]
    pub fn with_personal_columns(mut self, columns: PersonalColumns) -> Self {
        self.personal_columns = Some(Arc::new(columns));
        self
    }

    /// The personal columns their manifest declares; `None` when they were not read, and then no
    /// column can be determined not to be personal (AUD-4.9).
    #[must_use]
    pub fn personal_columns(&self) -> Option<&PersonalColumns> {
        self.personal_columns.as_deref()
    }

    /// The catalog schema document.
    #[must_use]
    pub fn schema(&self) -> &[u8] {
        &self.schema
    }

    /// The catalog state document.
    #[must_use]
    pub fn state(&self) -> &[u8] {
        &self.state
    }
}

/// Only the sizes, and whether the personal columns were read: the documents describe the data and are never written to a log (ENG-3.10).
impl fmt::Debug for CatalogDocuments {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("CatalogDocuments")
            .field("schema_size", &self.schema.len())
            .field("state_size", &self.state.len())
            .field("has_personal_columns", &self.personal_columns.is_some())
            .finish()
    }
}
