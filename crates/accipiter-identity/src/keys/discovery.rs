//! Where the keys of an issuer are read: its discovery documents or its declared `jwks_uri`
//! (IDN-2.4).

use serde_json::Value;

/// The suffix of the `OpenID` Connect Discovery 1.0 document.
const OPENID_CONFIGURATION: &str = "/.well-known/openid-configuration";

/// The suffix of the RFC 8414 document, read when the first one cannot be.
const AUTHORIZATION_SERVER: &str = "/.well-known/oauth-authorization-server";

/// Where the key set of an issuer is found.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum KeyLocation {
    /// In the `jwks_uri` of a discovery document, at these addresses in order.
    Discovery { documents: [String; 2] },
    /// At the declared `jwks_uri`.
    Declared { jwks_uri: String },
}

impl KeyLocation {
    /// The location for an issuer address and an optional declared `jwks_uri`.
    pub(crate) fn new(issuer: &str, jwks_uri: Option<&str>) -> Self {
        if let Some(jwks_uri) = jwks_uri {
            return Self::Declared {
                jwks_uri: jwks_uri.to_owned(),
            };
        }
        let base = issuer.strip_suffix('/').unwrap_or(issuer);
        Self::Discovery {
            documents: [
                format!("{base}{OPENID_CONFIGURATION}"),
                format!("{base}{AUTHORIZATION_SERVER}"),
            ],
        }
    }
}

/// The `jwks_uri` of a discovery document, if it is a JSON object with a string `jwks_uri`.
pub(crate) fn jwks_uri(document: &[u8]) -> Option<String> {
    let value: Value = serde_json::from_slice(document).ok()?;
    value.get("jwks_uri")?.as_str().map(str::to_owned)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn idn_2_4_discovery_addresses_follow_the_issuer() {
        let expected = KeyLocation::Discovery {
            documents: [
                "https://login.test.example/realm/.well-known/openid-configuration".to_owned(),
                "https://login.test.example/realm/.well-known/oauth-authorization-server"
                    .to_owned(),
            ],
        };
        assert_eq!(
            KeyLocation::new("https://login.test.example/realm", None),
            expected
        );
        assert_eq!(
            KeyLocation::new("https://login.test.example/realm/", None),
            expected
        );
        assert_eq!(
            KeyLocation::new(
                "https://login.test.example/realm",
                Some("https://k.example/c")
            ),
            KeyLocation::Declared {
                jwks_uri: "https://k.example/c".to_owned()
            }
        );
    }

    #[test]
    fn idn_2_4_the_jwks_uri_of_a_discovery_document() {
        let document = br#"{"issuer":"https://a.example","jwks_uri":"https://a.example/k"}"#;
        assert_eq!(jwks_uri(document).as_deref(), Some("https://a.example/k"));
        assert_eq!(jwks_uri(br#"{"jwks_uri":7}"#), None);
        assert_eq!(jwks_uri(b"[]"), None);
        assert_eq!(jwks_uri(b"not json"), None);
    }
}
