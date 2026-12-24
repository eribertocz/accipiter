//! The end record of a discover function that executes no query (DIS-1.7a, AUD-2.1a).

use std::collections::BTreeMap;

use super::{RequestContext, SealedContent, Status};
use crate::ModelVersion;

/// The one record of a request to a discover function that executes no query: a `request` end
/// record with `purpose = "discover"`. It has no start record, because no business data leaves.
#[derive(Debug, Clone, PartialEq)]
pub struct DiscoverEnd {
    /// The request; its `session_id` is that of its ticket, once the ticket passed its checks.
    pub context: RequestContext,
    /// `asked.action`: the `operationId` of the function.
    pub action: &'static str,
    /// `pinned.model`: the pinned model, once there is one.
    pub model: Option<ModelVersion>,
    /// The body of the request and the security context, encrypted when the record is written
    /// (AUD-3.2); `None` for a request without a body.
    pub sealed: Option<SealedContent>,
    /// The status, with the exact code of a rejection (AUD-2.2).
    pub status: Status,
    /// The time of each stage, in milliseconds, by stage name (AUD-3.5).
    pub timings_ms: BTreeMap<String, u64>,
    /// The codes of the Menura warnings of a rejected question (REC-6.6).
    pub warnings: Vec<String>,
}
