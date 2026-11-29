//! The identity a valid token yields (IDN-5.1).

use std::collections::{BTreeMap, BTreeSet};

use serde_json::Value;

use super::{IssuerId, Lane, Scope, ScopeInsufficient, SecurityEvent, Subject};
use crate::UtcTimestamp;

/// The kind of user (IDN-2.2, IDN-8.3).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum UserType {
    /// A person of the organization.
    Internal,
    /// A person outside the organization.
    External,
    /// A program acting on its own behalf.
    Machine,
}

/// Who is calling, built from a validated token, for one request only (IDN-5.2, IDN-7.8).
///
/// It holds no part of the token except `jti` (IDN-1.7, IDN-5.3).
#[derive(Clone, Debug, PartialEq)]
pub struct Identity {
    /// The internal identifier of the issuer.
    pub issuer_id: IssuerId,
    /// The `sub` of the token. The user is the pair (issuer, subject) (IDN-2.5).
    pub subject: Subject,
    /// The kind of user (IDN-8.3).
    pub user_type: UserType,
    /// The default lane of the issuer.
    pub lane: Lane,
    /// The effective scopes (IDN-6.3).
    pub scopes: BTreeSet<Scope>,
    /// The roles, by their names in the model (IDN-7).
    pub roles: BTreeSet<String>,
    /// The attributes of the model, with the claim values unconverted (IDN-7.4). A missing claim
    /// is a missing attribute, never a default (IDN-7.5).
    pub attributes: BTreeMap<String, Value>,
    /// Who acts for the user, if anyone (IDN-8.1).
    pub actor: Option<String>,
    /// The `jti` of the token, if present.
    pub token_id: Option<String>,
    /// The `exp` of the token.
    pub expires_at: UtcTimestamp,
}

impl Identity {
    /// The `subject` handed to Menura: `<issuer_id>:<sub>` (IDN-7.6).
    #[must_use]
    pub fn menura_subject(&self) -> String {
        format!("{}:{}", self.issuer_id.as_str(), self.subject.as_str())
    }

    /// Checks that the identity has the scope a function requires (IDN-6.4 to IDN-6.6).
    ///
    /// # Errors
    ///
    /// [`ScopeInsufficient`] when the scope is not among the effective scopes. No scope implies
    /// another.
    pub fn require_scope(&self, required: Scope) -> Result<(), ScopeInsufficient> {
        if self.scopes.contains(&required) {
            Ok(())
        } else {
            Err(ScopeInsufficient { required })
        }
    }
}

/// A validated identity and the security events its validation produced.
#[derive(Clone, Debug, PartialEq)]
pub struct ValidatedIdentity {
    /// The identity.
    pub identity: Identity,
    /// The events, in the order they happened, for the caller to record (IDN-6.3).
    pub events: Vec<SecurityEvent>,
}

#[cfg(test)]
mod tests {
    use super::*;

    fn identity(scopes: &[Scope]) -> Option<Identity> {
        Some(Identity {
            issuer_id: IssuerId::new("company".to_owned()).ok()?,
            subject: Subject::new("alice".to_owned()).ok()?,
            user_type: UserType::Internal,
            lane: Lane::new("screen".to_owned()).ok()?,
            scopes: scopes.iter().copied().collect(),
            roles: BTreeSet::new(),
            attributes: BTreeMap::new(),
            actor: None,
            token_id: None,
            expires_at: UtcTimestamp::from_unix_nanoseconds(0),
        })
    }

    #[test]
    fn idn_7_6_menura_subject_is_issuer_and_sub() {
        let identity = identity(&[]).unwrap();
        assert_eq!(identity.menura_subject(), "company:alice");
    }

    #[test]
    fn idn_6_5_no_scopes_answers_insufficient_scope_for_every_function() {
        let identity = identity(&[]).unwrap();
        for scope in Scope::ALL {
            let refused = identity.require_scope(scope).unwrap_err();
            assert_eq!(refused.code(), "ACC_IDN_SCOPE_INSUFFICIENT");
        }
    }

    #[test]
    fn idn_6_4_admin_does_not_include_query() {
        let identity = identity(&[Scope::Admin]).unwrap();
        assert!(identity.require_scope(Scope::Admin).is_ok());
        assert_eq!(
            identity.require_scope(Scope::Query),
            Err(ScopeInsufficient {
                required: Scope::Query
            })
        );
    }

    #[test]
    fn idn_6_6_the_required_scope_is_checked() {
        let identity = identity(&[Scope::Query]).unwrap();
        assert!(identity.require_scope(Scope::Query).is_ok());
        assert!(identity.require_scope(Scope::Export).is_err());
    }
}
