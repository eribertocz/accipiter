//! The changes of the trusted issuers, as their `system` record `issuers_changed` holds them
//! (AUD-3.6): names of issuers, of fields and of scopes, never a secret nor the content of a
//! trust bundle.

/// How one issuer changed since the issuers last recorded (AUD-3.6).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum IssuerChangeKind {
    /// `added`: an issuer that was not recorded.
    Added,
    /// `removed`: a recorded issuer that is no longer declared.
    Removed,
    /// `changed`: a recorded issuer one of whose compared fields differs.
    Changed,
}

impl IssuerChangeKind {
    /// Its name in the record.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Added => "added",
            Self::Removed => "removed",
            Self::Changed => "changed",
        }
    }
}

/// The scopes added to and removed from the `max_scopes` of a changed issuer (AUD-3.6).
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct ScopeChanges {
    /// `scopes_added`, in ascending order.
    pub added: Vec<String>,
    /// `scopes_removed`, in ascending order.
    pub removed: Vec<String>,
}

/// One entry of `asked.changes` (AUD-3.6).
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct IssuerChange {
    /// `issuer_id`: the `id` of the issuer.
    pub issuer_id: String,
    /// `change`.
    pub change: IssuerChangeKind,
    /// `fields`: the names of the compared fields that differ, in the order of AUD-3.6; empty
    /// for an issuer added or removed.
    pub fields: Vec<&'static str>,
    /// `scopes_added` and `scopes_removed`, present when `max_scopes` changed.
    pub scopes: Option<ScopeChanges>,
}
