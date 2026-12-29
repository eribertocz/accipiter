//! The tools over the catalog of the user: its pages, its search, its elements, what they combine
//! and what the active model changed (DIS-2, DIS-3, DIS-4, DIS-8.2).

use accipiter_contracts::discover::DiscoverRejection;
use accipiter_core::{CatalogAsked, CatalogPage, CatalogReply, KnownVersions};
use accipiter_functions::{RequestBody, catalog};
use serde_json::{Value, json};

use super::{Answer, Call};
use crate::tool::Tool;

impl Call {
    /// The answer of a function over the catalog but its search.
    pub(super) async fn catalog(&self) -> Answer {
        let body = self.body(&self.arguments)?;
        let asked = self.asked(&body);
        let path = &self.shared.path;
        let reply = path
            .catalog(&self.discover(), &self.identity, &asked)
            .await?;
        match reply {
            CatalogReply::Page(CatalogPage::Page(page)) => self.document(&page),
            CatalogReply::Page(CatalogPage::NotModified {
                catalog_version, ..
            }) => Ok(json!({"catalog_version": catalog_version, "unchanged": true})),
            CatalogReply::Element(answer) => self.document(&answer),
            CatalogReply::Combinable(answer) => self.document(&answer),
            CatalogReply::Changes(answer) => self.document(&answer),
        }
    }

    /// What the call asks, whose arguments are `body`, or what is wrong with it.
    fn asked(&self, body: &[u8]) -> Result<CatalogAsked, DiscoverRejection> {
        let languages = self.languages.clone();
        match self.tool {
            Tool::ListCatalog => {
                let known = self.text("known_version").map(str::to_owned);
                let known = KnownVersions::These(known.into_iter().collect());
                catalog::read_page(&self.page(), known, Ok(self.ticket()), languages)
            }
            Tool::DescribeElement => {
                catalog::read_element(RequestBody::Read(body), Ok(None), languages)
            }
            Tool::Combinable => {
                catalog::read_combinable(RequestBody::Read(body), Ok(None), languages)
            }
            _ => Ok(catalog::changes(languages)),
        }
    }

    /// The parameters of the page asked for, as the query string of the function states them; `view`
    /// is `list` when the call does not say (MCP-3.8).
    fn page(&self) -> Vec<(String, String)> {
        let given = |name: &str| {
            let text = match self.arguments.get(name)? {
                Value::String(text) => text.clone(),
                other => other.to_string(),
            };
            Some((name.to_owned(), text))
        };
        let view = given("view").unwrap_or_else(|| ("view".to_owned(), "list".to_owned()));
        let others = [given("limit"), given("cursor")];
        [Some(view)].into_iter().chain(others).flatten().collect()
    }

    /// The answer of a search (DIS-4.5a).
    pub(super) async fn search_catalog(&self) -> Answer {
        let body = self.body(&self.arguments)?;
        let input = catalog::SearchInput::read(RequestBody::Read(&body));
        let received = self.discover();
        let languages = self.languages.clone();
        let answer = self.shared.path.search_catalog(
            &received,
            &self.identity,
            input.members(),
            languages,
            |catalogs| input.check(catalogs, Ok(None)),
        );
        self.document(&answer.await?)
    }
}
