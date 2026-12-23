//! The search of the catalog of a user (DIS-4): the work of a discover function, as those of
//! [`super::catalog`], over the same catalog.

use accipiter_contracts::discover::{DiscoverRejection, SearchAnswer, SearchBody};
use accipiter_contracts::documents::error::ErrorDocument;
use accipiter_ports::Identity;

use super::QueryPath;
use super::catalog::{CatalogAsked, internal, refused, rejected};
use super::discover::{DiscoverChecked, DiscoverReceived};

impl QueryPath {
    /// Answers `received` of `identity` with the matches of the search `asked`. Its text and its
    /// limit are checked before the model is read (DIS-3.1c), and the text is only in the sealed
    /// part of the record (DIS-4.6).
    ///
    /// # Errors
    ///
    /// The document of the first check that fails, as [`QueryPath::catalog`]; one of them is
    /// `ACC_DIS_SEARCH_TOO_LONG` (DIS-4.5).
    pub async fn search_catalog(
        &self,
        received: &DiscoverReceived,
        identity: &Identity,
        asked: &Result<CatalogAsked<SearchBody>, DiscoverRejection>,
    ) -> Result<SearchAnswer, Box<ErrorDocument>> {
        let request_id = received.request_id();
        let catalogs = &self.components.discover.catalogs;
        let body = asked.as_ref().ok().and_then(|asked| asked.body.as_ref());
        let check = || {
            let asked = asked.as_ref().map_err(|one| rejected(one, request_id))?;
            let search = catalogs.check_search(&asked.operation);
            Ok(DiscoverChecked {
                ticket: asked.ticket.clone(),
                request: (
                    asked.languages.clone(),
                    search.map_err(|one| rejected(&one, request_id))?,
                ),
            })
        };
        self.discover_or_refuse(received, identity, body, check, async |pin, request| {
            let (languages, search) = request;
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
