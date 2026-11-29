//! The service scopes (IDN-6.1).

/// A scope of the service. None implies another (IDN-6.4).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Scope {
    /// `accipiter:discover`.
    Discover,
    /// `accipiter:query`.
    Query,
    /// `accipiter:background`.
    Background,
    /// `accipiter:export`.
    Export,
    /// `accipiter:audit`.
    Audit,
    /// `accipiter:operate`.
    Operate,
    /// `accipiter:admin`.
    Admin,
}

impl Scope {
    /// Every scope, in the order of IDN-6.1.
    pub const ALL: [Self; 7] = [
        Self::Discover,
        Self::Query,
        Self::Background,
        Self::Export,
        Self::Audit,
        Self::Operate,
        Self::Admin,
    ];

    /// Returns the scope named `name`, compared exactly, or `None`.
    #[must_use]
    pub fn from_name(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|scope| scope.name() == name)
    }

    /// Returns the name of the scope, as tokens carry it.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Discover => "accipiter:discover",
            Self::Query => "accipiter:query",
            Self::Background => "accipiter:background",
            Self::Export => "accipiter:export",
            Self::Audit => "accipiter:audit",
            Self::Operate => "accipiter:operate",
            Self::Admin => "accipiter:admin",
        }
    }

    /// Whether an issuer of external users may grant this scope (IDN-2.6).
    #[must_use]
    pub const fn is_privileged(self) -> bool {
        matches!(self, Self::Audit | Self::Operate | Self::Admin)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn idn_6_1_every_scope_round_trips_by_name() {
        for scope in Scope::ALL {
            assert_eq!(Scope::from_name(scope.name()), Some(scope));
        }
        assert_eq!(Scope::from_name("ACCIPITER:QUERY"), None);
        assert_eq!(Scope::from_name("openid"), None);
    }
}
