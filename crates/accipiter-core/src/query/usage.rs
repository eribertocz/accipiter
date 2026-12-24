//! The count of what the queries ask for, by which a search orders equal matches (DIS-4.4a).

use accipiter_contracts::documents::audit_record::Purpose;
use accipiter_ports::PlanFacts;

use super::{DataComponents, Received};

impl DataComponents {
    /// Counts the metrics and fields of `facts`, the plan of `received`, which ended `ok`; only
    /// a request whose purpose is `query` counts.
    pub(super) fn count_usage(&self, received: &Received, facts: &PlanFacts) {
        if received.purpose == Purpose::Query {
            self.usage.count(&facts.metrics, &facts.dimensions);
        }
    }
}
