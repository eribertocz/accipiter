//! What a request presents besides its token, for sender-constrained tokens (IDN-10).

use std::fmt;

/// The scheme of the `Authorization` header that carried the token (IDN-1.5, IDN-10.3).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum TokenScheme {
    /// `Authorization: Bearer <token>`.
    Bearer,
    /// `Authorization: DPoP <token>` (RFC 9449, section 7.1).
    Dpop,
}

/// The request a `DPoP` proof is bound to, as a door read it (IDN-10.3). At a door that does not
/// support `DPoP`, its scheme alone counts (IDN-1.5, IDN-10.4).
///
/// Its [`fmt::Debug`] shows the scheme, the method and how many proofs there are, never a proof
/// (IDN-1.7). It has no [`fmt::Display`].
#[derive(Clone, PartialEq, Eq)]
pub struct ProofContext {
    scheme: TokenScheme,
    proofs: Vec<String>,
    method: String,
    uri: String,
}

impl ProofContext {
    /// The context of a request whose token came with `scheme`, with the values of its `DPoP`
    /// headers `proofs` in their order, its method `method` and its absolute URI `uri`.
    #[must_use]
    pub const fn new(
        scheme: TokenScheme,
        proofs: Vec<String>,
        method: String,
        uri: String,
    ) -> Self {
        Self {
            scheme,
            proofs,
            method,
            uri,
        }
    }

    /// The scheme the token came with.
    #[must_use]
    pub const fn scheme(&self) -> TokenScheme {
        self.scheme
    }

    /// The values of the `DPoP` headers, for the identity component only (IDN-5.3).
    #[must_use]
    pub fn expose_proofs(&self) -> &[String] {
        &self.proofs
    }

    /// The method of the request, such as `POST`.
    #[must_use]
    pub fn method(&self) -> &str {
        &self.method
    }

    /// The absolute URI of the request.
    #[must_use]
    pub fn uri(&self) -> &str {
        &self.uri
    }
}

impl fmt::Debug for ProofContext {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("ProofContext")
            .field("scheme", &self.scheme)
            .field("proofs", &self.proofs.len())
            .field("method", &self.method)
            .finish_non_exhaustive()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn idn_1_7_debug_never_shows_the_proof() {
        let context = ProofContext::new(
            TokenScheme::Dpop,
            vec!["eyJ0eXAiOiJkcG9wK2p3dCJ9.e30.c2ln".to_owned()],
            "GET".to_owned(),
            "https://accipiter.example/v1/models".to_owned(),
        );
        let shown = format!("{context:?}");
        assert_eq!(
            shown,
            r#"ProofContext { scheme: Dpop, proofs: 1, method: "GET", .. }"#
        );
        assert_eq!(context.expose_proofs().len(), 1);
    }
}
