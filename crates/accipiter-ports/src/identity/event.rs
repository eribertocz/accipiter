//! Security events found while building the identity, for the caller to record.

use crate::Scope;

/// A scope of the token that the ceiling of the issuer dropped (IDN-6.3).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum DroppedScope {
    /// A scope of the service outside the `max_scopes` of the issuer.
    Service(Scope),
    /// A scope that is not a scope of the service. Its text is not kept: it is part of the
    /// token (IDN-1.7).
    Foreign,
}

/// A security event. The request continues; the caller records it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum SecurityEvent {
    /// A scope above the ceiling was dropped (IDN-6.3).
    ScopeAboveCeiling(DroppedScope),
}

impl SecurityEvent {
    /// The code of the registry.
    #[must_use]
    pub const fn code(self) -> &'static str {
        match self {
            Self::ScopeAboveCeiling(_) => "ACC_IDN_SCOPE_ABOVE_CEILING",
        }
    }

    /// The fixed message of the code (ERR-1.10). It holds no value of the token.
    #[must_use]
    pub const fn message(self) -> &'static str {
        match self {
            Self::ScopeAboveCeiling(_) => "A scope of the access token was dropped.",
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn idn_6_3_the_event_carries_its_code_and_fixed_message() {
        for event in [
            SecurityEvent::ScopeAboveCeiling(DroppedScope::Service(Scope::Admin)),
            SecurityEvent::ScopeAboveCeiling(DroppedScope::Foreign),
        ] {
            assert_eq!(event.code(), "ACC_IDN_SCOPE_ABOVE_CEILING");
            assert_eq!(event.message(), "A scope of the access token was dropped.");
        }
    }
}
