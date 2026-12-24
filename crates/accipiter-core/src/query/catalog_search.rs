//! The search of the catalog of a user (DIS-4): the work of a discover function, as those of
//! [`super::catalog`], over the same catalog.

use accipiter_contracts::discover::{DiscoverRejection, SearchAnswer};
use accipiter_contracts::documents::error::ErrorDocument;
use accipiter_ports::{CatalogSearch, Catalogs, Identity};
use serde_json::{Map, Value};

use super::QueryPath;
use super::catalog::{internal, refused, rejected};
use super::discover::{DiscoverChecked, DiscoverReceived};

impl QueryPath {
    /// Answers `received` of `identity`, whose body has the members `body`, with the matches of
    /// its search, in the language that `languages`, the text of `Accept-Language`, asks for.
    /// `check` reads the body, checks its text and its limit with [`Catalogs::check_search`] and
    /// then reads the ticket, once the limits admitted the request and before the model is read
    /// (DIS-3.1c). The text is only in the sealed part of the record (DIS-4.6).
    ///
    /// # Errors
    ///
    /// The document of the first check that fails, as [`QueryPath::catalog`]; one of them is
    /// `ACC_DIS_SEARCH_TOO_LONG` (DIS-4.5).
    pub async fn search_catalog(
        &self,
        received: &DiscoverReceived,
        identity: &Identity,
        body: Option<&Map<String, Value>>,
        languages: Option<String>,
        check: impl FnOnce(&dyn Catalogs) -> Result<DiscoverChecked<CatalogSearch>, DiscoverRejection>,
    ) -> Result<SearchAnswer, Box<ErrorDocument>> {
        let request_id = received.request_id();
        let catalogs = &self.components.discover.catalogs;
        let check = || check(&**catalogs).map_err(|one| rejected(&one, request_id));
        self.discover_or_refuse(received, identity, body, check, async |pin, search| {
            let catalog = self.user_catalog(&pin, identity, request_id).await?;
            // It only computes, for tens of milliseconds, so it takes no thread that serves the
            // other requests.
            let searching =
                tokio::task::spawn_blocking(move || catalog.search(languages.as_deref(), &search));
            match searching.await {
                Ok(answer) => answer.map_err(|refusal| refused(refusal, request_id)),
                Err(_) => Err(internal(request_id)),
            }
        })
        .await
    }
}
