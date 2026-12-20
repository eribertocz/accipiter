//! What the sealed part of a `request` record holds, in clear text, before the audit component
//! encrypts it (AUD-3.2, AUD-5.2b).
//!
//! It is the only place where values enter an audit event: the filter values of the request and
//! the attribute values of the security context. Its `Debug` form shows none of them, and the
//! audit component writes it only encrypted (AUD-4.3, ENG-3.10).

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;

use serde_json::{Map, Value, json};

use accipiter_contracts::documents::request::Request;

use super::AuditError;
use crate::Identity;

/// The member of a request that the sealed part leaves out: the session ticket, which is never
/// stored (IDN-1.7, AUD-3.2).
const SESSION: &str = "session";

/// The security context of a request as the compiler receives it: the subject, the roles and the
/// attributes with their values (IDN-7, REC-6.2). The compiler crate builds the document it hands
/// over from this value, and the audit component seals this same value (AUD-3.2).
#[derive(Clone, PartialEq)]
pub struct SecurityContext {
    /// The subject handed to the compiler: `<issuer_id>:<sub>` (IDN-7.6).
    pub subject: String,
    /// The roles, by their names in the model.
    pub roles: BTreeSet<String>,
    /// The attributes, with their claim values (IDN-7.4).
    pub attributes: BTreeMap<String, Value>,
}

impl SecurityContext {
    /// The security context of `identity`.
    #[must_use]
    pub fn of(identity: &Identity) -> Self {
        Self {
            subject: identity.menura_subject(),
            roles: identity.roles.clone(),
            attributes: identity.attributes.clone(),
        }
    }

    /// Its members `subject`, `roles` and `attributes`, as a JSON object.
    #[must_use]
    pub fn members(&self) -> Map<String, Value> {
        let mut members = Map::new();
        members.insert("subject".to_owned(), json!(self.subject));
        members.insert("roles".to_owned(), json!(self.roles));
        members.insert("attributes".to_owned(), json!(self.attributes));
        members
    }
}

/// Only the names of the attributes: their values never appear in a log (AUD-4.3, ENG-3.10).
impl fmt::Debug for SecurityContext {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("SecurityContext")
            .field("attribute_names", &self.attributes.keys())
            .finish_non_exhaustive()
    }
}

/// The clear content of the sealed part of a request record (AUD-3.2): the complete original
/// request, with the values of its filters and without its member `session`, and the security
/// context handed to the compiler, with the values of its attributes.
#[derive(Clone, PartialEq)]
pub struct SealedContent {
    request: Value,
    security_context: SecurityContext,
}

impl SealedContent {
    /// The content of `request`, sent with `security_context`.
    ///
    /// # Errors
    ///
    /// [`AuditError::Internal`] when the request cannot be written as JSON.
    pub fn new(request: &Request, security_context: SecurityContext) -> Result<Self, AuditError> {
        let mut request = serde_json::to_value(request).map_err(|_| AuditError::Internal)?;
        let Value::Object(members) = &mut request else {
            return Err(AuditError::Internal);
        };
        members.remove(SESSION);
        Ok(Self {
            request,
            security_context,
        })
    }

    /// The document that is encrypted: `{"request": ..., "security_context": ...}` (AUD-5.2b).
    #[must_use]
    pub fn document(&self) -> Value {
        json!({
            "request": self.request,
            "security_context": Value::Object(self.security_context.members()),
        })
    }
}

/// Nothing of the content: it holds values (AUD-1.4, ENG-3.10).
impl fmt::Debug for SealedContent {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("SealedContent(..)")
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{IssuerId, Lane, Subject, UserType, UtcTimestamp};

    fn identity() -> Identity {
        Identity {
            issuer_id: IssuerId::new("company".to_owned()).unwrap(),
            subject: Subject::new("u-123".to_owned()).unwrap(),
            user_type: UserType::Internal,
            lane: Lane::new("screen".to_owned()),
            scopes: BTreeSet::new(),
            roles: BTreeSet::from(["zone_analyst".to_owned()]),
            attributes: BTreeMap::from([("zone".to_owned(), json!("north-7731"))]),
            actor: None,
            token_id: None,
            expires_at: UtcTimestamp::from_unix_nanoseconds(0),
        }
    }

    fn request() -> Request {
        accipiter_contracts::read_value(&json!({
            "contract": "accipiter.request",
            "contract_version": "1.0.0",
            "query": {"metrics": ["revenue"], "where": "orders.zone = 'north-7731'"},
            "session": "ticket.that-must-never-be-stored.sig"
        }))
        .unwrap()
    }

    #[test]
    fn aud_3_2_the_sealed_request_is_complete_without_its_session() {
        let content = SealedContent::new(&request(), SecurityContext::of(&identity())).unwrap();
        let document = content.document();
        assert_eq!(
            document["request"]["query"]["where"],
            "orders.zone = 'north-7731'"
        );
        assert!(document["request"].get("session").is_none());
        assert_eq!(document["request"]["contract"], "accipiter.request");
        assert_eq!(
            document["security_context"],
            json!({
                "subject": "company:u-123",
                "roles": ["zone_analyst"],
                "attributes": {"zone": "north-7731"}
            })
        );
    }

    #[test]
    fn aud_4_3_no_value_appears_in_the_debug_form() {
        let security_context = SecurityContext::of(&identity());
        let content = SealedContent::new(&request(), security_context.clone()).unwrap();
        let printed = format!("{content:?} {security_context:?}");
        assert!(!printed.contains("north-7731"), "{printed}");
        assert!(!printed.contains("ticket"), "{printed}");
        assert!(printed.contains("zone"), "{printed}");
    }
}
