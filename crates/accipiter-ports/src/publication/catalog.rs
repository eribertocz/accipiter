//! The catalog documents of a publication, as Menura receives them.

use std::fmt;

/// The catalog schema and catalog state documents a manifest names (MG-REQ-0245.4), as read
/// from the Mergus catalog: the bytes Menura receives (ENG-2.5).
#[derive(Clone, PartialEq, Eq)]
pub struct CatalogDocuments {
    schema: Vec<u8>,
    state: Vec<u8>,
}

impl CatalogDocuments {
    /// The catalog schema document `schema` and the catalog state document `state`.
    #[must_use]
    pub const fn new(schema: Vec<u8>, state: Vec<u8>) -> Self {
        Self { schema, state }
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

/// Only the sizes: the documents describe the data and are never written to a log (ENG-3.10).
impl fmt::Debug for CatalogDocuments {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("CatalogDocuments")
            .field("schema_size", &self.schema.len())
            .field("state_size", &self.state.len())
            .finish()
    }
}
