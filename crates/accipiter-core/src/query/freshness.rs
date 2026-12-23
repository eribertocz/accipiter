//! The freshness of the datasets of the caller, from the manifest of the pinned publication and
//! the relations of the model, never from the data (DIS-6).

use accipiter_contracts::codes::ErrorCode;
use accipiter_contracts::documents::error::ErrorDocument;
use accipiter_ports::{DatasetFreshness, Identity, ManifestId, PublicationState};

use super::description::describe;
use super::{DiscoverChecked, DiscoverPin, DiscoverReceived, QueryPath, failures};

/// The answer of freshness (DIS-6.1a).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Freshness {
    /// The identifier of the publication and `published_at`, as its manifest writes it; `None`
    /// without an adopted publication, and then there is no dataset.
    pub publication: Option<(ManifestId, String)>,
    /// The datasets the caller sees, in the order of the catalog.
    pub datasets: Vec<DatasetFreshness>,
}

impl QueryPath {
    /// The freshness, by the clock of Accipiter, of every dataset `identity` sees, for
    /// `received`, whose ticket `check` reads (DIS-6.1).
    ///
    /// # Errors
    ///
    /// As [`QueryPath::discover`]; without an adopted publication the answer is empty, not an
    /// error (DIS-1.8).
    pub async fn freshness(
        &self,
        received: &DiscoverReceived,
        identity: &Identity,
        check: impl FnOnce() -> Result<DiscoverChecked<()>, Box<ErrorDocument>>,
    ) -> Result<Freshness, Box<ErrorDocument>> {
        self.discover(received, identity, None, check, |pin, ()| {
            self.freshness_of(received, identity, pin)
        })
        .await
    }

    async fn freshness_of(
        &self,
        received: &DiscoverReceived,
        identity: &Identity,
        pin: DiscoverPin,
    ) -> Result<Freshness, Box<ErrorDocument>> {
        let request_id = received.request_id();
        let PublicationState::Adopted(publication) = &pin.publication else {
            return Ok(Freshness {
                publication: None,
                datasets: Vec::new(),
            });
        };
        let components = &self.components;
        let model = pin.active()?;
        let catalog = publication.catalog();
        let description = describe(components, identity, model, catalog, request_id)
            .await
            .map_err(|refusal| refusal.document)?;
        let internal = || Box::new(failures::code(ErrorCode::Internal, request_id));
        let manifest = publication.manifest().ok_or_else(internal)?;
        let discover = &components.discover;
        let sources = discover
            .sources
            .sources(model, catalog)
            .await
            .ok_or_else(internal)?;
        let now = components.clock.now_utc();
        let datasets = discover
            .freshness
            .freshness(description.document.bytes(), &sources, manifest, now)
            .ok_or_else(internal)?;
        Ok(Freshness {
            publication: Some((
                publication.manifest_id().clone(),
                manifest.published_at.as_str().to_owned(),
            )),
            datasets,
        })
    }
}
