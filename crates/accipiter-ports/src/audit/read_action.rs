//! The functions whose record is an `audit_read` one (AUD-2.4, RCP-6.6, DIS-8.1).

/// The function whose record is an `audit_read` one, and its `asked.action`: those that read the
/// audit log (AUD-2.4), and the explanation of a question (DIS-8.1).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ReadAction {
    /// `searchAudit` (AUD-8.1a).
    SearchAudit,
    /// `myQueries` (AUD-8.2a).
    MyQueries,
    /// `verifyAudit` (AUD-8.3a).
    VerifyAudit,
    /// `usage` (AUD-8.5a).
    Usage,
    /// `getFullReceipt`, the auditor level of a receipt (RCP-6.4a, RCP-6.6).
    GetFullReceipt,
    /// `getTechnicalReceipt`, the operator level of a receipt (RCP-6.5a, RCP-6.6).
    GetTechnicalReceipt,
    /// `compareReceipts`, by an auditor over a request of another identity (RCP-6.7a).
    CompareReceipts,
    /// `explain`, whose answer names access rules (DIS-8.1).
    Explain,
}

impl ReadAction {
    /// The `operationId` of its route.
    #[must_use]
    pub const fn operation(self) -> &'static str {
        match self {
            Self::SearchAudit => "searchAudit",
            Self::MyQueries => "myQueries",
            Self::VerifyAudit => "verifyAudit",
            Self::Usage => "usage",
            Self::GetFullReceipt => "getFullReceipt",
            Self::GetTechnicalReceipt => "getTechnicalReceipt",
            Self::CompareReceipts => "compareReceipts",
            Self::Explain => "explain",
        }
    }
}
