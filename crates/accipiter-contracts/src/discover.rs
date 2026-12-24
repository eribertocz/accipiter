//! What the discover functions that read the catalog of a user receive and answer (DIS-3.1a,
//! DIS-3.1b, DIS-3.2a, DIS-4.5a, DIS-5.3a, DIS-8.3a, DIS-9.5), the same through every door. The
//! answer of the catalog itself is the contract [`crate::documents::catalog`].

use serde::{Deserialize, Serialize};

use crate::codes::ErrorCode;
use crate::documents::catalog::{Dataset, DatasetField, Metric};
use crate::failure::AccipiterError;
use crate::presence::{Nullable, present};
use crate::request_id::RequestId;
use crate::stage_one::Rejection;
use crate::text::{CatalogVersion, NonEmptyText};

mod body;
mod search;
mod value_search;
mod values;

pub use body::{COMBINABLE_METRICS_MAX, CombinableBody, DiscoverBody, ElementBody, ReadBody};
pub use search::{Place, SearchAnswer, SearchBody, SearchMatch};
pub use value_search::{ValueMatch, ValueSearchAnswer, ValueSearchBody};
pub use values::ValuesBody;

/// The kind of an element of the catalog. Their order is that of an answer that mixes them
/// (DIS-8.3a).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ElementKind {
    /// `dataset`.
    Dataset,
    /// `field`.
    Field,
    /// `metric`.
    Metric,
}

/// One element, as `accipiter.catalog` writes it.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(untagged)]
pub enum Element {
    /// A dataset, with its fields.
    Dataset(Dataset),
    /// A field.
    Field(DatasetField),
    /// A metric.
    Metric(Metric),
}

/// The answer of seeing an element (DIS-3.1a).
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ElementAnswer {
    /// `catalog_version` (DIS-2.2).
    pub catalog_version: CatalogVersion,
    /// `model`: the version of the model.
    pub model: NonEmptyText,
    /// `language` (DIS-10.2a).
    pub language: NonEmptyText,
    /// `kind`, as the request gave it.
    pub kind: ElementKind,
    /// `element`.
    pub element: Element,
}

/// Two datasets joined by more than one path, with the two witness paths (DIS-3.3).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AmbiguousPath {
    /// `from`: the reference of a dataset.
    pub from: NonEmptyText,
    /// `to`: the reference of another one.
    pub to: NonEmptyText,
    /// `paths`, as Menura gives them.
    pub paths: Vec<Vec<NonEmptyText>>,
}

/// The answer of what can be combined (DIS-3.2a).
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct CombinableAnswer {
    /// `catalog_version` (DIS-2.2).
    pub catalog_version: CatalogVersion,
    /// `model`: the version of the model.
    pub model: NonEmptyText,
    /// `language` (DIS-10.2a).
    pub language: NonEmptyText,
    /// `datasets` every metric reaches, with their fields, possibly none.
    pub datasets: Vec<Dataset>,
    /// `ambiguous_paths` between two of them.
    pub ambiguous_paths: Vec<AmbiguousPath>,
    /// `more_ambiguous_paths`: whether there are more than those given.
    pub more_ambiguous_paths: bool,
}

/// How an element differs between two models. Their order is that of the news at an equal
/// reference (DIS-8.3a).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ChangeKind {
    /// `removed`: the user sees it no longer, with no reason (DIS-8.4).
    Removed,
    /// `renamed`: the same `id` with another reference.
    Renamed,
    /// `added`.
    Added,
    /// `changed`.
    Changed,
}

/// One change of the news of the model (DIS-8.3a).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CatalogChange {
    /// `kind`.
    pub kind: ElementKind,
    /// `reference`: in the current model, or in the previous one if it was removed.
    pub reference: NonEmptyText,
    /// `change`.
    pub change: ChangeKind,
    /// `previous_reference`: only of a renamed element.
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    pub previous_reference: Option<NonEmptyText>,
}

/// The answer of the news of the model (DIS-8.3a).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChangesAnswer {
    /// `model`: the version of the active model.
    pub model: NonEmptyText,
    /// `previous_model`: the version active immediately before, `null` when there is nothing to
    /// compare with (DIS-8.3b).
    pub previous_model: Nullable<NonEmptyText>,
    /// `changes`.
    pub changes: Vec<CatalogChange>,
}

/// The first check of DIS-3.1c that the form of a discover request fails. It carries no value of
/// the request (ENG-3.10): `location` names a member only.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DiscoverRejection {
    /// The size of the body, or a session given twice, with the code any function gives
    /// (REC-2.5, API-2.3a).
    Request(Rejection),
    /// `ACC_DIS_REQUEST_INVALID` (DIS-3.1b).
    Invalid {
        /// The JSON Pointer of the member, `""` for the whole body; `/` and the name of a query
        /// parameter.
        location: String,
    },
    /// `ACC_DIS_SEARCH_TOO_LONG`: a searched text with too many characters or too many different
    /// words (DIS-4.5).
    SearchTooLong,
}

impl DiscoverRejection {
    /// `ACC_DIS_REQUEST_INVALID` on the member or the query parameter `name`.
    #[must_use]
    pub fn on(name: &str) -> Self {
        Self::Invalid {
            location: crate::stage_one::pointer(name),
        }
    }

    /// The error of the rejection for the request `request_id`, with its `location`.
    #[must_use]
    pub fn error(&self, request_id: RequestId) -> AccipiterError {
        match self {
            Self::Request(rejection) => rejection.error(request_id),
            Self::Invalid { location } => {
                AccipiterError::new(ErrorCode::DisRequestInvalid, request_id)
                    .with_location(location.clone())
            }
            Self::SearchTooLong => AccipiterError::new(ErrorCode::DisSearchTooLong, request_id),
        }
    }
}
