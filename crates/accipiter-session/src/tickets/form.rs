//! The form of the ticket (`contracts/session-ticket.md`): its header and claims, how they are
//! written in RFC 8785 canonical JSON, and how a compact serialization is read into them.
//!
//! Reading checks only the form: a member missing, of another JSON type or not of its form is
//! malformed (`ACC_SES_TICKET_MALFORMED`). The values are checked afterwards, each by its own
//! check of SES-2.4. Members the contract does not name are ignored (SES-2.10).

use accipiter_contracts::base64;
use accipiter_contracts::canonical::canonical_json;
use accipiter_contracts::{RequestId, Timestamp, Uuid};
use serde_json::{Map, Value};

use super::strict_json;

/// The `typ` of a session ticket (SES-2.1).
pub(crate) const TICKET_TYPE: &str = "accipiter-session+jwt";

/// The `alg` of a session ticket: Ed25519 (RFC 8037).
pub(crate) const ALGORITHM: &str = "EdDSA";

/// The length of a `kid`: a SHA-256 thumbprint in base64url.
const KID_LENGTH: usize = 43;

/// The kind of a session (SES-4.3).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum SessionKind {
    /// A session over the current publication.
    Current,
    /// A session over an earlier publication.
    Past,
}

impl SessionKind {
    /// The value of the claim `kind`.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Current => "current",
            Self::Past => "past",
        }
    }

    fn from_claim(text: &str) -> Option<Self> {
        match text {
            "current" => Some(Self::Current),
            "past" => Some(Self::Past),
            _ => None,
        }
    }
}

/// The claims of a ticket (SES-2.2): what the session pins and who owns it. It holds no part
/// of the signed ticket, so it may be logged by its `session_id` (SES-2.8).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TicketClaims {
    /// `iss`: the `identity.resource` of the Accipiter that issued it.
    pub issuer: String,
    /// `jti`: the session identifier, a UUID version 7.
    pub session_id: Uuid,
    /// `issuer_id`: the `id` of the issuer of the owner's access token (SES-2.5).
    pub issuer_id: String,
    /// `sub`: the subject of the owner's access token (SES-2.5).
    pub subject: String,
    /// `iat`: the instant of issue, in whole seconds since the Unix epoch.
    pub issued_at: i64,
    /// `exp`: the expiry, in whole seconds since the Unix epoch.
    pub expires_at: i64,
    /// `env`: the environment (SES-1.5).
    pub environment: String,
    /// `model`: the pinned model version.
    pub model: String,
    /// `manifest`: the pinned `manifest_id` of Mergus.
    pub manifest: String,
    /// `ref`: the `reference_time` (SES-3.5).
    pub reference_time: Timestamp,
    /// `tz`: the IANA name of the time zone.
    pub time_zone: String,
    /// `kind`: current or past (SES-4.3).
    pub kind: SessionKind,
    /// `short`: whether the expiry was shortened (SES-3.6, SES-3.7), the `expiry_shortened` of
    /// the description (SES-5.1).
    pub expiry_shortened: bool,
}

impl TicketClaims {
    /// The payload, with exactly the claims of the contract.
    pub(crate) fn to_value(&self) -> Value {
        let mut members = Map::new();
        let mut text = |name: &str, value: &str| {
            members.insert(name.to_owned(), Value::from(value));
        };
        text("iss", &self.issuer);
        text("jti", self.session_id.as_str());
        text("issuer_id", &self.issuer_id);
        text("sub", &self.subject);
        text("env", &self.environment);
        text("model", &self.model);
        text("manifest", &self.manifest);
        text("ref", self.reference_time.as_str());
        text("tz", &self.time_zone);
        text("kind", self.kind.as_str());
        members.insert("iat".to_owned(), Value::from(self.issued_at));
        members.insert("exp".to_owned(), Value::from(self.expires_at));
        members.insert("short".to_owned(), Value::from(self.expiry_shortened));
        Value::Object(members)
    }

    fn from_members(members: &Map<String, Value>) -> Option<Self> {
        let text = |name: &str| {
            members
                .get(name)?
                .as_str()
                .filter(|value| !value.is_empty())
                .map(str::to_owned)
        };
        let session_id = Uuid::from(RequestId::parse(members.get("jti")?.as_str()?).ok()?);
        Some(Self {
            issuer: text("iss")?,
            session_id,
            issuer_id: text("issuer_id")?,
            subject: text("sub")?,
            issued_at: members.get("iat")?.as_i64().filter(|value| *value >= 0)?,
            expires_at: members.get("exp")?.as_i64().filter(|value| *value >= 1)?,
            environment: text("env")?,
            model: text("model")?,
            manifest: text("manifest")?,
            reference_time: Timestamp::try_from(text("ref")?).ok()?,
            time_zone: text("tz")?,
            kind: SessionKind::from_claim(members.get("kind")?.as_str()?)?,
            expiry_shortened: members.get("short")?.as_bool()?,
        })
    }
}

/// A ticket read for its form, before its values are checked.
pub(crate) struct ReadTicket {
    pub(crate) algorithm: String,
    pub(crate) ticket_type: String,
    pub(crate) kid: String,
    pub(crate) claims: TicketClaims,
    /// The first two parts and the `.` between them: what the signature covers.
    pub(crate) signing_input: String,
    pub(crate) signature: Vec<u8>,
}

/// The protected header of a ticket signed by the key `kid`, in canonical JSON.
pub(crate) fn header(kid: &str) -> Option<String> {
    let mut members = Map::new();
    members.insert("alg".to_owned(), Value::from(ALGORITHM));
    members.insert("kid".to_owned(), Value::from(kid));
    members.insert("typ".to_owned(), Value::from(TICKET_TYPE));
    canonical_json(&Value::Object(members)).ok()
}

/// Whether `kid` has the form of a `kid`: 43 symbols of base64url.
fn is_kid(kid: &str) -> bool {
    kid.len() == KID_LENGTH && base64::decode_url(kid).is_some()
}

/// Reads the compact serialization `text`, or `None` when it is malformed.
pub(crate) fn read(text: &str) -> Option<ReadTicket> {
    let mut parts = text.split('.');
    let (Some(header), Some(payload), Some(signature), None) =
        (parts.next(), parts.next(), parts.next(), parts.next())
    else {
        return None;
    };
    let header_members = strict_json::object(&base64::decode_url(header)?)?;
    let payload_members = strict_json::object(&base64::decode_url(payload)?)?;
    let signature = base64::decode_url(signature)?;
    if header_members.contains_key("crit") {
        return None;
    }
    let member = |name: &str| header_members.get(name)?.as_str().map(str::to_owned);
    let kid = member("kid").filter(|kid| is_kid(kid))?;
    Some(ReadTicket {
        algorithm: member("alg")?,
        ticket_type: member("typ")?,
        kid,
        claims: TicketClaims::from_members(&payload_members)?,
        signing_input: format!("{header}.{payload}"),
        signature,
    })
}

#[cfg(test)]
mod tests {
    use accipiter_contracts::base64::{decode_url as decode, encode_url as encode};

    #[test]
    fn ses_2_1_the_vectors_of_rfc_4648_without_padding() {
        let vectors = [
            ("", ""),
            ("f", "Zg"),
            ("fo", "Zm8"),
            ("foo", "Zm9v"),
            ("foob", "Zm9vYg"),
            ("fooba", "Zm9vYmE"),
            ("foobar", "Zm9vYmFy"),
        ];
        for (bytes, text) in vectors {
            assert_eq!(encode(bytes.as_bytes()), text);
            assert_eq!(decode(text).unwrap(), bytes.as_bytes());
        }
        assert_eq!(encode(&[0xfb, 0xff]), "-_8");
        assert_eq!(decode("-_8").unwrap(), [0xfb, 0xff]);
    }

    #[test]
    fn ses_2_10_padding_other_alphabets_and_stray_bits_are_not_base64url() {
        for text in ["Zg==", "Zm9v+", "Zm9v/", "Z", "Zh", "Zm9 v", "Zm9vY"] {
            assert_eq!(decode(text), None, "{text}");
        }
    }
}
