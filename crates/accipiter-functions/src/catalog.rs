//! Reading the input of the functions over the catalog of a user: a page of it, an element, what
//! combines, the news of the model and a search (DIS-2, DIS-3, DIS-4, DIS-8.2).
//!
//! What is wrong with a request goes to the core, which answers it in its place among the checks:
//! its parameters or its body first, then its session (DIS-3.1c).

mod parameters;

use accipiter_contracts::discover::{DiscoverBody, DiscoverRejection, ReadBody, SearchBody};
use accipiter_core::interfaces::{CatalogSearch, Catalogs};
use accipiter_core::{CatalogAsked, CatalogOperation, DiscoverChecked, KnownVersions};
use serde_json::{Map, Value};

use crate::body::RequestBody;
use crate::ticket::{OutsideTicket, only_ticket};

/// The page of the catalog that the parameters `given`, each a name and its value, ask for, for a
/// client that has the versions `known` and reads `languages` (DIS-2.4a, DIS-10.2).
///
/// # Errors
///
/// The [`DiscoverRejection`] of the first check that fails.
pub fn read_page(
    given: &[(String, String)],
    known: KnownVersions,
    outside: OutsideTicket,
    languages: Option<String>,
) -> Result<CatalogAsked, DiscoverRejection> {
    let page = parameters::page(given, known)?;
    Ok(CatalogAsked {
        operation: CatalogOperation::Page(page),
        ticket: outside.map_err(DiscoverRejection::Request)?,
        languages,
        body: None,
    })
}

/// The element of the catalog that `body` asks for (DIS-3.1a).
///
/// # Errors
///
/// The [`DiscoverRejection`] of the first check that fails.
pub fn read_element(
    body: RequestBody<'_>,
    outside: OutsideTicket,
    languages: Option<String>,
) -> Result<CatalogAsked, DiscoverRejection> {
    with_ticket(body, outside, languages, CatalogOperation::Element)
}

/// What `body` asks to combine (DIS-3.2a).
///
/// # Errors
///
/// The [`DiscoverRejection`] of the first check that fails.
pub fn read_combinable(
    body: RequestBody<'_>,
    outside: OutsideTicket,
    languages: Option<String>,
) -> Result<CatalogAsked, DiscoverRejection> {
    with_ticket(body, outside, languages, CatalogOperation::Combinable)
}

/// The news of the model, which read no session: they compare the active model (DIS-8.3a).
#[must_use]
pub const fn changes(languages: Option<String>) -> CatalogAsked {
    CatalogAsked {
        operation: CatalogOperation::Changes,
        ticket: None,
        languages,
        body: None,
    }
}

/// What `body` asks, made an `operation`, with the ticket of the body or the one `outside` it,
/// never both (API-2.3a).
fn with_ticket<B: DiscoverBody>(
    body: RequestBody<'_>,
    outside: OutsideTicket,
    languages: Option<String>,
    operation: fn(B) -> CatalogOperation,
) -> Result<CatalogAsked, DiscoverRejection> {
    let (body, in_body, members) = body.discover::<B>()?;
    Ok(CatalogAsked {
        operation: operation(body),
        ticket: only_ticket(outside, in_body)?,
        languages,
        body: Some(members),
    })
}

/// The body of a search, once read (DIS-4.5a).
pub struct SearchInput(Result<ReadBody<SearchBody>, DiscoverRejection>);

impl SearchInput {
    /// Reads `body`; what is wrong with it is told by [`SearchInput::check`].
    #[must_use]
    pub fn read(body: RequestBody<'_>) -> Self {
        Self(body.discover())
    }

    /// The members of the body, if it has the form of one.
    #[must_use]
    pub fn members(&self) -> Option<&Map<String, Value>> {
        self.0.as_ref().ok().map(|(_, _, members)| members)
    }

    /// The checks of the search: its body, its text and its limit by `catalogs`, and then its
    /// ticket (DIS-3.1c).
    ///
    /// # Errors
    ///
    /// The [`DiscoverRejection`] of the first check that fails.
    pub fn check(
        &self,
        catalogs: &dyn Catalogs,
        outside: OutsideTicket,
    ) -> Result<DiscoverChecked<CatalogSearch>, DiscoverRejection> {
        let (body, in_body, _) = self.0.as_ref().map_err(Clone::clone)?;
        let request = catalogs.check_search(body)?;
        Ok(DiscoverChecked {
            ticket: only_ticket(outside, in_body.clone())?,
            request,
        })
    }
}
