//! The count of what the queries ask for, by which a search orders equal matches (DIS-4.4a).

use accipiter_contracts::documents::audit_record::Purpose;

use super::DataComponents;
use super::admission::Admitted;

impl DataComponents {
    /// Counts the metrics and fields of the plan of `started`, which ended `ok`; only
    /// a request whose purpose is `query` counts, and a collection counts nothing: its job did.
    pub(super) fn count_usage(&self, started: &Admitted) {
        let is_query = started.received.purpose == Purpose::Query;
        if is_query && started.question.collected().is_none() {
            let facts = &started.plan.facts;
            self.usage.count(&facts.metrics, &facts.dimensions);
        }
    }
}
