//! The discover functions: their limits, `[discover]` of the configuration (DIS-1.9), and the
//! interfaces of what the component of the catalog computes for the core: the question of
//! "values of a field" (DIS-5) and the freshness of the datasets (DIS-6).

mod declared;

use std::fmt;
use std::num::NonZeroU64;
use std::sync::Arc;

use accipiter_contracts::common::Door;
use accipiter_contracts::documents::request::RequestForm;
use serde_json::{Map, Value};

pub use declared::{DeclaredFields, InvalidFields};

use crate::{ActiveModel, CatalogDocuments, PortFuture, PublicationManifest, UtcTimestamp};

/// The keys of `[discover]`, each within its range (DIS-1.9).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DiscoverSettings {
    /// `search_max_chars`: the longest text a search accepts.
    pub search_max_chars: u32,
    /// `search_page_size`: the results of a page of a search.
    pub search_page_size: u32,
    /// `values_max`: the most values of a field one answer holds (DIS-5.3).
    pub values_max: u32,
    /// `value_search_max_distinct`: the most distinct values a field searched by value has.
    pub value_search_max_distinct: u32,
    /// `value_search_max_matches`: the most values an answer of the search by value
    /// holds (DIS-9.5).
    pub value_search_max_matches: u32,
    /// `value_search_fields`: the fields searched by value (DIS-9.1).
    pub value_search_fields: DeclaredFields,
}

impl Default for DiscoverSettings {
    /// The values of the keys that are absent (DIS-1.9).
    fn default() -> Self {
        Self {
            search_max_chars: 200,
            search_page_size: 50,
            values_max: 1_000,
            value_search_max_distinct: 10_000,
            value_search_max_matches: 20,
            value_search_fields: DeclaredFields::default(),
        }
    }
}

/// What the capabilities state of the configuration in force, the same for every identity
/// (DIS-7.1, DIS-7.1a).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Installation {
    /// The doors that are turned on.
    pub doors: Vec<Door>,
    /// The version of Menura.
    pub menura_version: String,
    /// The limits of each lane by the name of the lane, each an object with the names of
    /// `[limits.defaults]`: a caller reads those of its own (DIS-7.1a). Those per user come from
    /// [`crate::RequestLimits::standing`], because they may differ in one lane (LIM-4.6).
    pub limits: Map<String, Value>,
    /// Whether a client may choose its time zone (SES-3.3).
    pub client_time_zone_allowed: bool,
    /// The longest session (SES-3.6).
    pub max_session_seconds: NonZeroU64,
}

/// What "values of a field" asks, read from the body of its request (DIS-5.3a). Its `Debug` form
/// shows neither text of the user (ENG-3.10).
#[derive(Clone, PartialEq, Eq)]
pub struct ValuesAsked {
    /// `field`: a reference, as the client wrote it.
    pub field: String,
    /// `contains`: the text the values must contain (DIS-5.3b).
    pub contains: Option<String>,
    /// `filter`: a filter expression of the compiler, never read here (PRI-5).
    pub filter: Option<String>,
    /// `limit`: the most values answered, at least 1.
    pub limit: u32,
}

impl fmt::Debug for ValuesAsked {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("ValuesAsked")
            .field("has_contains", &self.contains.is_some())
            .field("has_filter", &self.filter.is_some())
            .field("limit", &self.limit)
            .finish_non_exhaustive()
    }
}

/// Why "values of a field" asks nothing.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ValuesRefusal {
    /// The catalog of the user has no field with that reference (DIS-1.3, DIS-5.3a).
    NotFound,
    /// `contains` narrows a field whose logical type is not `text` (DIS-5.3b).
    ContainsNotText,
    /// The description of the model cannot be read: an unexpected failure (ERR-1.9).
    Unreadable,
}

/// Writes the question of "values of a field" (DIS-5.3a).
pub trait ValuesQuestions: Send + Sync {
    /// The question whose rows are the values `asked`, over `description`, the document the
    /// compiler gives of the model for the identity that asks.
    ///
    /// # Errors
    ///
    /// [`ValuesRefusal`] when there is nothing to ask.
    fn question(
        &self,
        description: &[u8],
        asked: &ValuesAsked,
    ) -> Result<RequestForm, ValuesRefusal>;
}

/// The relations a question on one dataset may read, whoever asks (DIS-6.5).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DatasetSources {
    /// The normalized name of the dataset.
    pub dataset: String,
    /// The physical relations: its own, those of its summaries and those its row visibility
    /// reads.
    pub sources: Vec<String>,
}

/// Reads the relations of every dataset of a model (DIS-6.5). They do not depend on who asks, so
/// they are used only inside Accipiter: an answer never names them. Their first reading of a
/// model may be long: it is shared, and holds no thread that serves other requests.
pub trait ModelSources: Send + Sync {
    /// The relations of the datasets of `model`, read against the schema of `catalog`; `None`
    /// when the model cannot be read, an unexpected failure (ERR-1.9).
    fn sources<'a>(
        &'a self,
        model: &'a ActiveModel,
        catalog: &'a CatalogDocuments,
    ) -> PortFuture<'a, Option<Arc<[DatasetSources]>>>;
}

/// The status of a dataset in the answer of freshness (DIS-6.1a, DIS-6.4).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FreshnessStatus {
    /// `healthy`.
    Healthy,
    /// `stale`.
    Stale,
    /// `degraded`.
    Degraded,
    /// `unknown`: a dataset with no version.
    Unknown,
}

impl FreshnessStatus {
    /// The text of the status in the answer.
    #[must_use]
    pub const fn text(self) -> &'static str {
        match self {
            Self::Healthy => "healthy",
            Self::Stale => "stale",
            Self::Degraded => "degraded",
            Self::Unknown => "unknown",
        }
    }
}

/// How fresh the data of one dataset is (DIS-6.1a). It names no table.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DatasetFreshness {
    /// `dataset`: its reference.
    pub dataset: String,
    /// `data_as_of`, as the manifest writes it.
    pub data_as_of: Option<String>,
    /// `target_seconds`.
    pub target_seconds: Option<u64>,
    /// `age_seconds`.
    pub age_seconds: Option<u64>,
    /// `meets_target`.
    pub meets_target: Option<bool>,
    /// `status`.
    pub status: FreshnessStatus,
}

/// Computes how fresh the datasets of a user are (DIS-6).
pub trait DatasetFreshnesses: Send + Sync {
    /// The freshness at `now` of each dataset of `description`, the document the compiler gives
    /// of the model for the identity that asks, in its order. `sources` are those of every
    /// dataset of the model, and `manifest` states their tables. `None` when the description
    /// cannot be read, an unexpected failure (ERR-1.9).
    fn freshness(
        &self,
        description: &[u8],
        sources: &[DatasetSources],
        manifest: &PublicationManifest,
        now: UtcTimestamp,
    ) -> Option<Vec<DatasetFreshness>>;
}

#[cfg(test)]
mod tests {
    use super::ValuesAsked;

    #[test]
    fn eng_3_10_no_text_of_the_user_is_in_the_debug_form() {
        let asked = ValuesAsked {
            field: "ZONES.NAME".to_owned(),
            contains: Some("text-6620".to_owned()),
            filter: Some("filter-6620".to_owned()),
            limit: 5,
        };
        let printed = format!("{asked:?}");
        assert!(!printed.contains("6620"), "{printed}");
        assert!(!printed.contains("ZONES"), "{printed}");
    }
}
