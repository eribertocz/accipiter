//! The interfaces of the catalog of a user (DIS-2, DIS-3, DIS-8.2): what a component makes of a
//! model description, which holds only what that user may see (DIS-1.1). `accipiter-catalog`
//! implements them without I/O and without a clock.

use std::fmt;
use std::sync::Arc;

use accipiter_contracts::discover::{
    CatalogChange, CombinableAnswer, CombinableBody, DiscoverRejection, ElementAnswer, ElementBody,
    SearchAnswer, SearchBody,
};
use accipiter_contracts::documents::catalog::Catalog;
use accipiter_contracts::{CatalogVersion, NonEmptyText};

use crate::{
    CatalogDocuments, DescribeAnswer, DescribeFailure, FieldValueList, Identity, ModelDescription,
    ModelVersion, PageLimit, PortFuture,
};

/// What a catalog depends on before it is described: the loaded model, which is a version and a
/// catalog schema, every role and attribute of the admitted security context, and the personal
/// columns of the publication (DIS-2.5).
#[derive(Debug, Clone, Copy)]
pub struct CatalogKey<'a> {
    /// The version of the model.
    pub version: &'a ModelVersion,
    /// The catalog documents it is read against. Only their schema and their
    /// personal columns count.
    pub catalog: &'a CatalogDocuments,
    /// The identity, for its roles and attributes.
    pub identity: &'a Identity,
}

/// How much of each element a page has (DIS-2.4a).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum CatalogView {
    /// `full`: everything the catalog holds.
    #[default]
    Full,
    /// `list`: datasets and metrics without detail.
    List,
}

/// The versions of the catalog a client already has (DIS-2.3).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum KnownVersions {
    /// Any version it may have (`*`).
    Any,
    /// These ones, as the client wrote them.
    These(Vec<String>),
}

impl KnownVersions {
    /// Whether the client already has `version`.
    #[must_use]
    pub fn hold(&self, version: &CatalogVersion) -> bool {
        match self {
            Self::Any => true,
            Self::These(known) => known.iter().any(|known| known == version.as_str()),
        }
    }
}

/// One page of the catalog, as a client asks for it (DIS-2.4a).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CatalogPageRequest {
    /// `view`.
    pub view: CatalogView,
    /// `limit`: the most elements of the page.
    pub limit: PageLimit,
    /// `cursor`: the `next_cursor` of the previous page.
    pub cursor: Option<String>,
    /// The versions the client has. They are compared last (DIS-3.1c).
    pub known: KnownVersions,
}

/// A search whose text and limit are within their ranges (DIS-4.5).
#[derive(Clone, PartialEq, Eq)]
pub struct CatalogSearch {
    /// The text as it came, for which a cursor is valid (DIS-2.4b).
    pub text: String,
    /// Its different words, as they are compared (DIS-4.2a).
    pub words: Vec<String>,
    /// The most matches of the page.
    pub limit: usize,
    /// `cursor`: the `next_cursor` of the previous page.
    pub cursor: Option<String>,
}

/// The searched text may be personal data, so it is not shown (DIS-4.6).
impl fmt::Debug for CatalogSearch {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("CatalogSearch(..)")
    }
}

/// The answer of a page (DIS-2.3).
#[derive(Debug, Clone, PartialEq)]
pub enum CatalogPage {
    /// The page.
    Page(Box<Catalog>),
    /// The client has this version of the catalog: no content.
    NotModified {
        /// The version.
        catalog_version: CatalogVersion,
        /// The language of the catalog.
        language: NonEmptyText,
    },
}

/// Why a catalog does not answer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CatalogRefusal {
    /// The cursor is damaged, or not of this function, these parameters and this version
    /// (DIS-2.4b).
    CursorInvalid,
    /// A reference is not in the catalog of this user, whether it exists for others or not
    /// (DIS-1.3).
    NotFound {
        /// Its place in the request, when the request has several.
        location: Option<String>,
    },
}

/// The catalog of one user in one model. `languages` is the text of `Accept-Language`, if the
/// request has one: the language of each answer is chosen from it (DIS-10.2a).
pub trait UserCatalog: Send + Sync {
    /// One page (DIS-2.4a).
    ///
    /// # Errors
    ///
    /// [`CatalogRefusal::CursorInvalid`].
    fn page(
        &self,
        languages: Option<&str>,
        request: &CatalogPageRequest,
    ) -> Result<CatalogPage, CatalogRefusal>;

    /// One element (DIS-3.1a).
    ///
    /// # Errors
    ///
    /// [`CatalogRefusal::NotFound`].
    fn element(
        &self,
        languages: Option<&str>,
        body: &ElementBody,
    ) -> Result<ElementAnswer, CatalogRefusal>;

    /// What can be combined with some metrics (DIS-3.2a).
    ///
    /// # Errors
    ///
    /// [`CatalogRefusal::NotFound`] on the first reference that is not a metric of the catalog.
    fn combinable(
        &self,
        languages: Option<&str>,
        body: &CombinableBody,
    ) -> Result<CombinableAnswer, CatalogRefusal>;

    /// One page of what `search` finds, in the order of DIS-4.3. It reads only memory.
    ///
    /// # Errors
    ///
    /// [`CatalogRefusal::CursorInvalid`], also when this replica does not hold the count of the
    /// use that ordered the first page (DIS-4.4b).
    fn search(
        &self,
        languages: Option<&str>,
        search: &CatalogSearch,
    ) -> Result<SearchAnswer, CatalogRefusal>;

    /// The list of at most `limit` values of the field `reference`; `None` when this catalog has
    /// no such field.
    fn value_list(&self, reference: &str, limit: u32) -> Option<FieldValueList>;

    /// The fingerprint of the permissions it was described for (DIS-9.3).
    fn permissions(&self) -> &str;
}

/// The catalog of a key; `None` when the model cannot be read or its description does not have
/// its form.
pub type CatalogOutcome = Result<Option<Arc<dyn UserCatalog>>, DescribeFailure>;

/// Makes the catalogs of the users and keeps the last ones used (DIS-2.5).
pub trait Catalogs: Send + Sync {
    /// The catalog of `key`: the one kept, or the one made of what `describe` gives, which is
    /// kept from then on. `describe` runs only when it is needed, and simultaneous requests for
    /// one key describe and make its catalog once: the others wait for it.
    ///
    /// # Errors
    ///
    /// The failure of `describe`, which is not kept.
    fn catalog<'a>(
        &'a self,
        key: CatalogKey<'a>,
        describe: PortFuture<'a, Result<DescribeAnswer, DescribeFailure>>,
    ) -> PortFuture<'a, CatalogOutcome>;

    /// What changed from `previous` to `current`, two descriptions for the same security context
    /// (DIS-8.3a). `None` when one of them does not have its form.
    fn changes(
        &self,
        previous: &ModelDescription,
        current: &ModelDescription,
    ) -> Option<Vec<CatalogChange>>;

    /// Checks the text and the limit of `body`, before any catalog is looked for (DIS-3.1c,
    /// DIS-4.5).
    ///
    /// # Errors
    ///
    /// The [`DiscoverRejection`] of the first one that is out of its range.
    fn check_search(&self, body: &SearchBody) -> Result<CatalogSearch, DiscoverRejection>;
}

#[cfg(test)]
mod tests {
    use super::KnownVersions;

    #[test]
    fn dis_2_3_a_known_version_is_equal_or_any() {
        let text = format!("acc-cat1:{}", "0f".repeat(32));
        let version = text.clone().try_into().unwrap();
        assert!(KnownVersions::Any.hold(&version));
        assert!(KnownVersions::These(vec!["x".to_owned(), text]).hold(&version));
        assert!(!KnownVersions::These(vec!["x".to_owned()]).hold(&version));
        assert!(!KnownVersions::These(Vec::new()).hold(&version));
    }
}
