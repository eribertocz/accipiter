//! The titles and the descriptions of the tools: constants, with no text of the model, the data or
//! the configuration (MCP-3.3).

use super::Tool;

/// The description of `open_session`.
const OPEN_SESSION: &str = "\
    Opens a session and returns its ticket. Requests that carry the ticket in `session` see the \
    same model, the same publication of the data, the same reference time and the same time zone. \
    With `at` or `manifest_id` the session is in the past. The ticket lasts `duration_seconds`, or \
    8 hours unless this installation sets another duration, and never longer than its maximum; \
    `expires_at` states when it ends.";

/// The description of `list_catalog`.
const LIST_CATALOG: &str = "\
    Returns the datasets and the metrics this user may ask for, in pages. `view` is `list` when \
    absent; `full` adds fields and descriptions. With `known_version` equal to the current \
    `catalog_version`, it returns only `unchanged`.";

/// The description of `query`.
const QUERY: &str = "\
    Runs a question over the model, given as a semantic `query` or as `sql` over the model, never \
    both. It returns the rows with a signed receipt. A result over the limits of this tool returns \
    no row: `inline` is false, `rows` is null and `row_count` states its size, so that the question \
    can be narrowed or summarized.";

impl Tool {
    /// Its title.
    pub(super) const fn title(self) -> &'static str {
        match self {
            Self::Capabilities => "Capabilities and own limits",
            Self::OpenSession => "Open a session",
            Self::DescribeSession => "Describe a session and its news",
            Self::RenewSession => "Renew a session",
            Self::ListCatalog => "List the catalog",
            Self::SearchCatalog => "Search the catalog",
            Self::DescribeElement => "Describe an element",
            Self::Combinable => "What can be combined",
            Self::ModelChanges => "Changes of the model",
            Self::Freshness => "Freshness of the data",
            Self::FieldValues => "Values of a field",
            Self::SearchValues => "Search by value",
            Self::Query => "Query",
            Self::GetReceipt => "Retrieve a receipt",
            Self::VerifyReceipt => "Verify a receipt",
            Self::CompareReceipts => "Compare two own requests",
        }
    }

    /// Its description.
    pub(super) const fn description(self) -> &'static str {
        match self {
            Self::Capabilities => {
                "Returns the tools this token may call, its limits and its own usage, and the \
                 versions of this installation. It needs no model."
            }
            Self::OpenSession => OPEN_SESSION,
            Self::DescribeSession => {
                "Returns what the session of a ticket pins, and whether the data or the model \
                 changed since it was opened."
            }
            Self::RenewSession => {
                "Returns a new ticket with the current model and the current publication of the \
                 data, and states what changed."
            }
            Self::ListCatalog => LIST_CATALOG,
            Self::SearchCatalog => {
                "Searches datasets, fields and metrics by the words of `text`, best matches first."
            }
            Self::DescribeElement => "Returns one dataset, field or metric by its reference.",
            Self::Combinable => {
                "Returns the datasets and fields that can be asked together with all the metrics \
                 of `metrics`, and the ambiguous paths between datasets."
            }
            Self::ModelChanges => {
                "Returns what the active model added, removed, changed or renamed with respect to \
                 the previous one, as far as this user may see it."
            }
            Self::Freshness => {
                "Returns the publication of the data in use and how recent each dataset is."
            }
            Self::FieldValues => {
                "Returns the distinct values of a field that this user may see, with a receipt."
            }
            Self::SearchValues => "Finds in which fields a value that contains `text` appears.",
            Self::Query => QUERY,
            Self::GetReceipt => "Returns the signed receipt of a request of this user.",
            Self::VerifyReceipt => {
                "Checks the signature of a receipt and states whether it is valid and trustworthy."
            }
            Self::CompareReceipts => {
                "Compares two requests of this user by their `request_id`: whether the result is \
                 the same and in what the requests differ."
            }
        }
    }
}
