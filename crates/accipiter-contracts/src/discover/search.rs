//! The request and the answer of the search of the catalog (DIS-4.5a).

use std::fmt;

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

use super::body::{DiscoverBody, SESSION, optional, required};
use super::{DiscoverRejection, ElementKind};
use crate::text::{CatalogVersion, NonEmptyText, SessionTicket};

/// The body of a search (DIS-4.5a), with its types checked. Its ranges depend on the limits
/// configured, so the core checks them.
#[derive(Clone, PartialEq, Eq)]
pub struct SearchBody {
    /// `text`.
    pub text: String,
    /// `limit`: the most matches of the page. A negative one is read as 0, which is out of its
    /// range too.
    pub limit: Option<u64>,
    /// `cursor`: the `next_cursor` of the previous page.
    pub cursor: Option<String>,
}

impl DiscoverBody for SearchBody {
    const MEMBERS: &'static [&'static str] = &["text", "limit", "cursor"];

    fn read_members(
        members: &Map<String, Value>,
    ) -> Result<(Self, Option<SessionTicket>), DiscoverRejection> {
        let text = required(members, "text")?;
        let limit = members.get("limit").map(integer).transpose()?;
        let cursor = optional(members, "cursor")?;
        let session = optional(members, SESSION)?;
        let body = Self {
            text,
            limit,
            cursor,
        };
        Ok((body, session))
    }
}

/// The integer `limit`, whatever its range.
fn integer(limit: &Value) -> Result<u64, DiscoverRejection> {
    if limit.is_i64() || limit.is_u64() {
        Ok(limit.as_u64().unwrap_or(0))
    } else {
        Err(DiscoverRejection::on("limit"))
    }
}

/// The searched text may be personal data, so it is not shown (DIS-4.6).
impl fmt::Debug for SearchBody {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("SearchBody(..)")
    }
}

/// Where a text of an element is, from best to worst (DIS-4.2b).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Place {
    /// `name`: the reference, or a label in any language.
    Name,
    /// `synonym`.
    Synonym,
    /// `description`.
    Description,
    /// `ai_context`: any other text of its `value`.
    AiContext,
}

/// One match of a search.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct SearchMatch {
    /// `kind`.
    pub kind: ElementKind,
    /// `reference`.
    pub reference: NonEmptyText,
    /// `id`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub id: Option<NonEmptyText>,
    /// `label`, in the language of the answer if it is translated.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub label: Option<String>,
    /// `description`, likewise.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    /// `matched_in`: the place of the worst word.
    pub matched_in: Place,
}

/// The answer of a search. It never says how many results there are (DIS-4.5a).
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct SearchAnswer {
    /// `catalog_version` (DIS-2.2).
    pub catalog_version: CatalogVersion,
    /// `model`: the version of the model.
    pub model: NonEmptyText,
    /// `language` (DIS-10.2a).
    pub language: NonEmptyText,
    /// `matches`, in the order of DIS-4.3.
    pub matches: Vec<SearchMatch>,
    /// `next_cursor`: absent in the last page.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub next_cursor: Option<NonEmptyText>,
}
