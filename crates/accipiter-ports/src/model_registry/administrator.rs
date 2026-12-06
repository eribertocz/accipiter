//! The identity that performs an operation of the registry (ADM-3.3, ADM-3.4).

use crate::identity::{Identity, IssuerId, Subject};

/// Who performs an operation of the registry: the pair (issuer, subject) of IDN-2.5.
///
/// Two administrators are the same only when both the issuer and the subject are equal: the same
/// `sub` in two issuers is two people (IDN-2.5).
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Administrator {
    issuer_id: IssuerId,
    subject: Subject,
}

impl Administrator {
    /// The administrator `subject` of the issuer `issuer_id`.
    #[must_use]
    pub const fn new(issuer_id: IssuerId, subject: Subject) -> Self {
        Self { issuer_id, subject }
    }

    /// The internal identifier of the issuer.
    #[must_use]
    pub const fn issuer_id(&self) -> &IssuerId {
        &self.issuer_id
    }

    /// The `sub` of the token.
    #[must_use]
    pub const fn subject(&self) -> &Subject {
        &self.subject
    }

    /// The Menura subject, `<issuer_id>:<sub>` (IDN-7.6): how an entry shows who registered,
    /// proposed, approved or activated (ADM-3.3).
    #[must_use]
    pub fn menura_subject(&self) -> String {
        format!("{}:{}", self.issuer_id.as_str(), self.subject.as_str())
    }
}

impl From<&Identity> for Administrator {
    fn from(identity: &Identity) -> Self {
        Self::new(identity.issuer_id.clone(), identity.subject.clone())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn administrator(issuer: &str, subject: &str) -> Administrator {
        Administrator::new(
            IssuerId::new(issuer.to_owned()).unwrap(),
            Subject::new(subject.to_owned()).unwrap(),
        )
    }

    #[test]
    fn idn_2_5_administrators_compare_by_issuer_and_subject() {
        assert_eq!(
            administrator("company", "alice"),
            administrator("company", "alice")
        );
        assert_ne!(
            administrator("company", "alice"),
            administrator("partner", "alice")
        );
        assert_ne!(
            administrator("company", "alice"),
            administrator("company", "bob")
        );
    }

    #[test]
    fn idn_7_6_an_administrator_is_shown_as_the_menura_subject() {
        assert_eq!(
            administrator("company", "alice").menura_subject(),
            "company:alice"
        );
    }
}
