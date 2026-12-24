//! The bodies of the discover functions (DIS-3.1b) and the checks of their form, in the order of
//! DIS-3.1c: the fields and their types first, in the order in which the rule of the function
//! lists them, and then their ranges in the same order.

use std::collections::BTreeSet;

use serde::Deserialize;
use serde::de::DeserializeOwned;
use serde_json::{Map, Value};

use super::{DiscoverRejection, ElementKind};
use crate::stage_one::{Rejection, RequestSizeLimit, first_unknown, object_members};
use crate::text::{NonEmptyText, SessionTicket};

/// The most metrics of one request of what can be combined (DIS-3.2a).
pub const COMBINABLE_METRICS_MAX: usize = 50;

/// The member that every body may carry (API-2.3).
pub(super) const SESSION: &str = "session";

/// A body as it was read: what it asks, its ticket if it has one, and its members as they came.
pub type ReadBody<B> = (B, Option<SessionTicket>, Map<String, Value>);

/// The body of a discover function.
pub trait DiscoverBody: Sized {
    /// The members of its rule, in their order, without `session`.
    const MEMBERS: &'static [&'static str];

    /// Reads `members`, already known to be only those of the body: types first, then ranges.
    ///
    /// # Errors
    ///
    /// The [`DiscoverRejection`] of the first check that fails.
    fn read_members(
        members: &Map<String, Value>,
    ) -> Result<(Self, Option<SessionTicket>), DiscoverRejection>;

    /// Reads `bytes`: its size, a JSON object, its first unknown member, and its own members.
    /// It gives the ticket and the members as they came besides.
    ///
    /// # Errors
    ///
    /// The [`DiscoverRejection`] of the first check that fails.
    fn read(bytes: &[u8], limit: RequestSizeLimit) -> Result<ReadBody<Self>, DiscoverRejection> {
        if bytes.len() > limit.bytes() {
            return Err(DiscoverRejection::Request(Rejection::TooLarge));
        }
        let members = object_members(bytes).ok_or_else(|| DiscoverRejection::Invalid {
            location: String::new(),
        })?;
        let known: Vec<&str> = Self::MEMBERS.iter().copied().chain([SESSION]).collect();
        if let Some(name) = first_unknown(&members, &known) {
            return Err(DiscoverRejection::on(name));
        }
        let (body, session) = Self::read_members(&members)?;
        Ok((body, session, members))
    }
}

/// The body of seeing an element (DIS-3.1a).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ElementBody {
    /// `kind`.
    pub kind: ElementKind,
    /// `reference`, compared byte for byte.
    pub reference: NonEmptyText,
}

impl DiscoverBody for ElementBody {
    const MEMBERS: &'static [&'static str] = &["kind", "reference"];

    fn read_members(
        members: &Map<String, Value>,
    ) -> Result<(Self, Option<SessionTicket>), DiscoverRejection> {
        let kind = required(members, "kind")?;
        let reference: String = required(members, "reference")?;
        let session = optional(members, SESSION)?;
        let reference =
            NonEmptyText::try_from(reference).map_err(|_| DiscoverRejection::on("reference"))?;
        Ok((Self { kind, reference }, session))
    }
}

/// The body of what can be combined (DIS-3.2a): 1 to [`COMBINABLE_METRICS_MAX`] different
/// metric references.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CombinableBody {
    metrics: Vec<NonEmptyText>,
}

impl CombinableBody {
    /// `metrics`, in the order in which they came.
    #[must_use]
    pub fn metrics(&self) -> &[NonEmptyText] {
        &self.metrics
    }

    /// The pointer of the metric at `index`.
    #[must_use]
    pub fn location(index: usize) -> String {
        format!("/metrics/{index}")
    }

    /// The first metric that is empty or repeated is rejected at its place, and their number at
    /// `/metrics`.
    fn checked(metrics: Vec<String>) -> Result<Self, DiscoverRejection> {
        if metrics.is_empty() || metrics.len() > COMBINABLE_METRICS_MAX {
            return Err(DiscoverRejection::on("metrics"));
        }
        let mut seen = BTreeSet::new();
        let checked = metrics.into_iter().enumerate().map(|(index, metric)| {
            NonEmptyText::try_from(metric)
                .ok()
                .filter(|metric| seen.insert(metric.clone()))
                .ok_or_else(|| DiscoverRejection::Invalid {
                    location: Self::location(index),
                })
        });
        checked
            .collect::<Result<_, _>>()
            .map(|metrics| Self { metrics })
    }
}

impl DiscoverBody for CombinableBody {
    const MEMBERS: &'static [&'static str] = &["metrics"];

    fn read_members(
        members: &Map<String, Value>,
    ) -> Result<(Self, Option<SessionTicket>), DiscoverRejection> {
        let items: Vec<Value> = required(members, "metrics")?;
        let metrics: Vec<String> = items
            .iter()
            .enumerate()
            .map(|(index, item)| {
                String::deserialize(item).map_err(|_| DiscoverRejection::Invalid {
                    location: Self::location(index),
                })
            })
            .collect::<Result<_, _>>()?;
        let session = optional(members, SESSION)?;
        Ok((Self::checked(metrics)?, session))
    }
}

/// The member `name` as a `T`; a missing one is rejected like one of another type.
pub(super) fn required<T: DeserializeOwned>(
    members: &Map<String, Value>,
    name: &str,
) -> Result<T, DiscoverRejection> {
    optional(members, name)?.ok_or_else(|| DiscoverRejection::on(name))
}

/// The member `name` as a `T`, `None` when absent.
pub(super) fn optional<T: DeserializeOwned>(
    members: &Map<String, Value>,
    name: &str,
) -> Result<Option<T>, DiscoverRejection> {
    members
        .get(name)
        .map(|value| T::deserialize(value).map_err(|_| DiscoverRejection::on(name)))
        .transpose()
}
