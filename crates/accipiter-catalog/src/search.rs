//! The search over the catalog of a user (DIS-4): which texts of an element are searched, and
//! the page of the matches that a request asks for.

mod page;
mod texts;

use std::sync::Arc;

use accipiter_contracts::discover::{DiscoverRejection, SearchBody};
use accipiter_ports::CatalogSearch;

use crate::comparison::{SearchLimits, searched_words};
use crate::{UsageTable, UsageTables};

pub(crate) use page::page;
pub(crate) use texts::searched_catalog;

/// What the searches of a replica share: the usage that orders equal matches, and the limits.
pub struct SearchSettings {
    /// The tables of usage (DIS-4.4a).
    pub usage: Arc<dyn UsageTables>,
    /// The limits of a searched text and of a page (DIS-4.5).
    pub limits: SearchLimits,
}

/// No count: every search orders equal matches by reference.
struct NoUsage;

impl UsageTables for NoUsage {
    fn table(&self) -> Arc<UsageTable> {
        Arc::default()
    }

    fn table_of(&self, digest: &[u8; 32]) -> Option<Arc<UsageTable>> {
        Some(self.table()).filter(|table| table.digest() == digest)
    }
}

/// No usage, and the default limits.
impl Default for SearchSettings {
    fn default() -> Self {
        Self {
            usage: Arc::new(NoUsage),
            limits: SearchLimits::default(),
        }
    }
}

impl SearchSettings {
    /// The search that `body` asks for: its text first, then its limit (DIS-3.1c).
    pub(crate) fn check(&self, body: &SearchBody) -> Result<CatalogSearch, DiscoverRejection> {
        let words = searched_words(&body.text, self.limits)?;
        let limit = body.limit.map_or(Ok(self.limits.page), |limit| {
            usize::try_from(limit)
                .ok()
                .filter(|limit| (1..=self.limits.page).contains(limit))
                .ok_or_else(|| DiscoverRejection::on("limit"))
        });
        Ok(CatalogSearch {
            text: body.text.clone(),
            words,
            limit: limit?,
            cursor: body.cursor.clone(),
        })
    }
}
