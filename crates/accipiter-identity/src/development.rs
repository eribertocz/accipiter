//! The test issuer of development mode: its key pair, its tokens and its keys for the validator
//! (IDN-12.1, IDN-12.5 to IDN-12.8).

use std::fmt;
use std::fmt::Write as _;
use std::sync::Arc;

use accipiter_contracts::canonical::canonical_json;
use accipiter_ports::{
    AccessToken, DevelopmentIssueFailed, DevelopmentToken, DevelopmentTokenIssuer,
    DevelopmentTokenRequest, IssuerId, PortFuture, Randomness, UtcTimestamp,
};
use aws_lc_rs::signature::{Ed25519KeyPair, KeyPair};
use serde_json::{Map, Value, json};

use crate::configuration::{DEVELOPMENT_ID, DEVELOPMENT_ISSUER, IdentitySettings};
use crate::keys::{KeySet, KeySource, KeysUnavailable};
use accipiter_contracts::base64;

/// The `kid` of the key of the test issuer (IDN-12.8).
const KEY_ID: &str = "dev";

/// The test issuer, with a key pair generated at start-up and kept only in memory
/// (IDN-12.5).
pub struct DevelopmentIssuer {
    id: IssuerId,
    audience: String,
    /// The resource identifier of the MCP door, when it is turned on (MCP-2.4b).
    mcp_resource: Option<String>,
    key_pair: Ed25519KeyPair,
    keys: Arc<KeySet>,
}

impl fmt::Debug for DevelopmentIssuer {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("DevelopmentIssuer")
            .field("id", &self.id)
            .finish_non_exhaustive()
    }
}

impl DevelopmentIssuer {
    /// Generates the key pair of the test issuer from `randomness`, for the resource of
    /// `settings`; `None` outside development mode (IDN-12.2).
    ///
    /// # Errors
    ///
    /// [`DevelopmentIssueFailed`] when the randomness fails.
    pub fn generate(
        settings: &IdentitySettings,
        randomness: &dyn Randomness,
    ) -> Result<Option<Self>, DevelopmentIssueFailed> {
        let Some(issuer) = settings
            .issuers()
            .iter()
            .find(|issuer| issuer.issuer() == DEVELOPMENT_ISSUER)
        else {
            return Ok(None);
        };
        let mut seed = [0_u8; 32];
        randomness
            .fill(&mut seed)
            .map_err(|_| DevelopmentIssueFailed)?;
        let key_pair =
            Ed25519KeyPair::from_seed_unchecked(&seed).map_err(|_| DevelopmentIssueFailed)?;
        let public_key = base64::encode_url(key_pair.public_key().as_ref());
        let document =
            json!({"keys": [{"kty": "OKP", "crv": "Ed25519", "kid": KEY_ID, "x": public_key}]});
        let keys = KeySet::from_json(document.to_string().as_bytes())
            .map_err(|_| DevelopmentIssueFailed)?;
        Ok(Some(Self {
            id: IssuerId::new(DEVELOPMENT_ID.to_owned()).map_err(|_| DevelopmentIssueFailed)?,
            audience: issuer.audience().to_owned(),
            mcp_resource: settings.mcp_resource().map(str::to_owned),
            key_pair,
            keys: Arc::new(keys),
        }))
    }

    /// The keys of `inner`, with the key of the test issuer for its issuer (IDN-12.6).
    #[must_use]
    pub fn key_source<S: KeySource>(&self, inner: S) -> DevelopmentKeySource<S> {
        DevelopmentKeySource {
            id: self.id.clone(),
            keys: Arc::clone(&self.keys),
            inner,
        }
    }

    /// The claims of a token for `request`, issued at `now` with the identifier `jti`.
    fn claims(&self, request: &DevelopmentTokenRequest, now: UtcTimestamp, jti: &str) -> Value {
        let audience = request.resource.as_ref().unwrap_or(&self.audience);
        let issued_at = now.unix_nanoseconds().div_euclid(1_000_000_000);
        let mut claims = request.attributes.clone();
        let registered: Map<String, Value> = [
            ("iss", json!(DEVELOPMENT_ISSUER)),
            ("sub", json!(request.subject)),
            ("aud", json!(audience)),
            ("iat", json!(issued_at)),
            (
                "exp",
                json!(issued_at + i128::from(request.lifetime_seconds)),
            ),
            ("jti", json!(jti)),
            ("scope", json!(request.scopes.join(" "))),
            ("roles", json!(request.roles)),
        ]
        .into_iter()
        .map(|(name, value)| (name.to_owned(), value))
        .collect();
        claims.extend(registered);
        Value::Object(claims)
    }
}

/// A UUID version 4 (RFC 9562, section 5.4) from `randomness`.
fn uuid_v4(randomness: &dyn Randomness) -> Result<String, DevelopmentIssueFailed> {
    let mut bytes = [0_u8; 16];
    randomness
        .fill(&mut bytes)
        .map_err(|_| DevelopmentIssueFailed)?;
    bytes[6] = (bytes[6] & 0x0f) | 0x40;
    bytes[8] = (bytes[8] & 0x3f) | 0x80;
    let mut text = String::with_capacity(36);
    for (index, byte) in bytes.iter().enumerate() {
        if matches!(index, 4 | 6 | 8 | 10) {
            text.push('-');
        }
        let _ = write!(text, "{byte:02x}");
    }
    Ok(text)
}

impl DevelopmentTokenIssuer for DevelopmentIssuer {
    fn issuer_id(&self) -> &IssuerId {
        &self.id
    }

    fn knows_resource(&self, resource: &str) -> bool {
        resource == self.audience || self.mcp_resource.as_deref() == Some(resource)
    }

    fn issue(
        &self,
        request: &DevelopmentTokenRequest,
        now: UtcTimestamp,
        randomness: &dyn Randomness,
    ) -> Result<DevelopmentToken, DevelopmentIssueFailed> {
        if let Some(resource) = &request.resource
            && !self.knows_resource(resource)
        {
            return Err(DevelopmentIssueFailed);
        }
        let header = json!({"alg": "EdDSA", "kid": KEY_ID, "typ": "at+jwt"});
        let claims = self.claims(request, now, &uuid_v4(randomness)?);
        let encode = |value: &Value| {
            canonical_json(value)
                .map(|text| base64::encode_url(text.as_bytes()))
                .map_err(|_| DevelopmentIssueFailed)
        };
        let signing_input = format!("{}.{}", encode(&header)?, encode(&claims)?);
        let signature = self.key_pair.sign(signing_input.as_bytes());
        let token = format!("{signing_input}.{}", base64::encode_url(signature.as_ref()));
        Ok(DevelopmentToken {
            access_token: AccessToken::new(token),
            expires_in_seconds: request.lifetime_seconds,
        })
    }
}

/// The keys of another source, with the key of the test issuer (IDN-12.6).
#[derive(Debug)]
pub struct DevelopmentKeySource<S> {
    id: IssuerId,
    keys: Arc<KeySet>,
    inner: S,
}

impl<S: KeySource> KeySource for DevelopmentKeySource<S> {
    fn keys(&self, issuer: &IssuerId) -> Result<Arc<KeySet>, KeysUnavailable> {
        if *issuer == self.id {
            return Ok(Arc::clone(&self.keys));
        }
        self.inner.keys(issuer)
    }

    fn keys_after_unknown_key(&self, issuer: &IssuerId) -> Result<Arc<KeySet>, KeysUnavailable> {
        if *issuer == self.id {
            return Ok(Arc::clone(&self.keys));
        }
        self.inner.keys_after_unknown_key(issuer)
    }

    fn keys_awaiting<'a>(
        &'a self,
        issuer: &'a IssuerId,
    ) -> PortFuture<'a, Result<Arc<KeySet>, KeysUnavailable>> {
        if *issuer == self.id {
            return Box::pin(std::future::ready(Ok(Arc::clone(&self.keys))));
        }
        self.inner.keys_awaiting(issuer)
    }

    fn keys_after_unknown_key_awaiting<'a>(
        &'a self,
        issuer: &'a IssuerId,
    ) -> PortFuture<'a, Result<Arc<KeySet>, KeysUnavailable>> {
        if *issuer == self.id {
            return Box::pin(std::future::ready(Ok(Arc::clone(&self.keys))));
        }
        self.inner.keys_after_unknown_key_awaiting(issuer)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use accipiter_ports::SeededRandomness;

    #[test]
    fn idn_12_8_jti_is_a_uuid_version_4() {
        let text = uuid_v4(&SeededRandomness::new(3)).unwrap();
        assert_eq!(text.len(), 36);
        assert_eq!(text.get(14..15), Some("4"));
        assert!(matches!(text.get(19..20), Some("8" | "9" | "a" | "b")));
    }
}
