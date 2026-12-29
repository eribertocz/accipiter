//! The fixed list of tools of the door: the name of each, its function of the core and the scopes
//! it requires (MCP-3.1, MCP-3.2). A tool of a later version is not here, and so is unknown.

mod texts;

use accipiter_contracts::documents::audit_record::Purpose;
use accipiter_core::{Identity, Scope};
use serde_json::{Value, json};

use crate::schema;

/// A tool of the door, in the order of `tools/list`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Tool {
    /// `capabilities` (DIS-7).
    Capabilities,
    /// `open_session` (SES-3).
    OpenSession,
    /// `describe_session` (SES-5.1, SES-5.2).
    DescribeSession,
    /// `renew_session` (SES-5.4).
    RenewSession,
    /// `list_catalog` (DIS-2).
    ListCatalog,
    /// `search_catalog` (DIS-4).
    SearchCatalog,
    /// `describe_element` (DIS-3.1).
    DescribeElement,
    /// `combinable` (DIS-3.2).
    Combinable,
    /// `model_changes` (DIS-8.2).
    ModelChanges,
    /// `freshness` (DIS-6).
    Freshness,
    /// `field_values` (DIS-5).
    FieldValues,
    /// `search_values` (DIS-9).
    SearchValues,
    /// `query` (REC).
    Query,
    /// `get_receipt` (API-4.2).
    GetReceipt,
    /// `verify_receipt` (RCP-6.2a).
    VerifyReceipt,
    /// `compare_receipts` (RCP-6.7a).
    CompareReceipts,
}

/// The scopes a tool requires.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Scopes {
    /// Every one of these: any valid token when there is none.
    All(&'static [Scope]),
    /// One of these.
    Any(&'static [Scope]),
}

impl Scopes {
    /// Every scope of the tool, which its 403 names (MCP-6.3).
    pub(crate) const fn named(self) -> &'static [Scope] {
        match self {
            Self::All(scopes) | Self::Any(scopes) => scopes,
        }
    }

    /// Whether the effective scopes of `identity` allow the tool.
    fn allow(self, identity: &Identity) -> bool {
        let holds = |scope: &Scope| identity.scopes.contains(scope);
        match self {
            Self::All(scopes) => scopes.iter().all(holds),
            Self::Any(scopes) => scopes.iter().any(holds),
        }
    }
}

impl Tool {
    /// Every tool, in the order of MCP-3.2.
    pub(crate) const ALL: [Self; 16] = [
        Self::Capabilities,
        Self::OpenSession,
        Self::DescribeSession,
        Self::RenewSession,
        Self::ListCatalog,
        Self::SearchCatalog,
        Self::DescribeElement,
        Self::Combinable,
        Self::ModelChanges,
        Self::Freshness,
        Self::FieldValues,
        Self::SearchValues,
        Self::Query,
        Self::GetReceipt,
        Self::VerifyReceipt,
        Self::CompareReceipts,
    ];

    /// The tool of the name `name`, compared exactly (check 10 of MCP-2.2a).
    pub(crate) fn named(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|tool| tool.name() == name)
    }

    /// The tools that `identity` may call, in their order (MCP-3.2).
    pub(crate) fn of(identity: &Identity) -> impl Iterator<Item = Self> {
        Self::ALL
            .into_iter()
            .filter(|tool| tool.scopes().allow(identity))
    }

    /// Its name.
    pub(crate) const fn name(self) -> &'static str {
        match self {
            Self::Capabilities => "capabilities",
            Self::OpenSession => "open_session",
            Self::DescribeSession => "describe_session",
            Self::RenewSession => "renew_session",
            Self::ListCatalog => "list_catalog",
            Self::SearchCatalog => "search_catalog",
            Self::DescribeElement => "describe_element",
            Self::Combinable => "combinable",
            Self::ModelChanges => "model_changes",
            Self::Freshness => "freshness",
            Self::FieldValues => "field_values",
            Self::SearchValues => "search_values",
            Self::Query => "query",
            Self::GetReceipt => "get_receipt",
            Self::VerifyReceipt => "verify_receipt",
            Self::CompareReceipts => "compare_receipts",
        }
    }

    /// The `operationId` of its function of the API door, which the audit log names (MCP-2.2b).
    pub(crate) const fn operation(self) -> &'static str {
        match self {
            Self::Capabilities => "capabilities",
            Self::OpenSession => "openSession",
            Self::DescribeSession => "describeSession",
            Self::RenewSession => "renewSession",
            Self::ListCatalog => "getCatalog",
            Self::SearchCatalog => "searchCatalog",
            Self::DescribeElement => "getCatalogElement",
            Self::Combinable => "combinable",
            Self::ModelChanges => "catalogChanges",
            Self::Freshness => "freshness",
            Self::FieldValues => "fieldValues",
            Self::SearchValues => "searchValues",
            Self::Query => "query",
            Self::GetReceipt => "getReceipt",
            Self::VerifyReceipt => "verifyReceipt",
            Self::CompareReceipts => "compareReceipts",
        }
    }

    /// The scopes it requires, those of its function (MCP-3.2).
    pub(crate) const fn scopes(self) -> Scopes {
        match self {
            Self::Capabilities | Self::VerifyReceipt => Scopes::All(&[]),
            Self::OpenSession | Self::DescribeSession | Self::RenewSession => {
                Scopes::Any(&[Scope::Discover, Scope::Query])
            }
            Self::ListCatalog
            | Self::SearchCatalog
            | Self::DescribeElement
            | Self::Combinable
            | Self::ModelChanges
            | Self::Freshness => Scopes::All(&[Scope::Discover]),
            Self::FieldValues | Self::SearchValues => Scopes::All(&[Scope::Discover, Scope::Query]),
            Self::Query | Self::GetReceipt | Self::CompareReceipts => Scopes::All(&[Scope::Query]),
        }
    }

    /// The purpose of its function in the audit log (AUD-2.1a): `query` for those that are not
    /// functions of discovery.
    pub(crate) const fn purpose(self) -> Purpose {
        match self {
            Self::OpenSession
            | Self::DescribeSession
            | Self::RenewSession
            | Self::Query
            | Self::GetReceipt
            | Self::VerifyReceipt
            | Self::CompareReceipts => Purpose::Query,
            _ => Purpose::Discover,
        }
    }

    /// Whether it may tell its progress (MCP-7.2).
    pub(crate) const fn tells_progress(self) -> bool {
        matches!(self, Self::Query | Self::FieldValues | Self::SearchValues)
    }

    /// Its declaration in `tools/list`, made only of constants (MCP-3.3, MCP-3.5, MCP-3.6).
    pub(crate) fn declaration(self) -> Value {
        json!({
            "annotations": {"openWorldHint": false, "readOnlyHint": true},
            "description": self.description(),
            "inputSchema": schema::arguments::of(self),
            "name": self.name(),
            "outputSchema": schema::answers::of(self),
            "title": self.title(),
        })
    }
}

#[cfg(test)]
mod tests;
