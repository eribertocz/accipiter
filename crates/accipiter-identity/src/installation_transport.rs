//! Which transport an installation has, and so which addresses of its issuers may be requested
//! (IDN-2.4).

/// The transport of an installation. Every check that depends on it asks this value.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum InstallationTransport {
    /// Every issuer address MUST use HTTPS.
    Https,
    /// Development mode (IDN-12): issuer addresses may also use plain HTTP.
    Development,
}

/// Whether `prefix` starts `address`, ignoring ASCII case, as URI schemes are compared.
fn has_scheme(address: &str, prefix: &str) -> bool {
    address
        .get(..prefix.len())
        .is_some_and(|start| start.eq_ignore_ascii_case(prefix))
}

impl InstallationTransport {
    /// Whether the address `address` of an issuer may be requested (IDN-2.4).
    pub(crate) fn permits(self, address: &str) -> bool {
        has_scheme(address, "https://")
            || (self == Self::Development && has_scheme(address, "http://"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn idn_2_4_only_https_outside_development_mode() {
        let https = InstallationTransport::Https;
        assert!(https.permits("https://login.test.example/certs"));
        assert!(https.permits("HTTPS://login.test.example/certs"));
        assert!(!https.permits("http://login.test.example/certs"));
        assert!(!https.permits("ftp://login.test.example/certs"));
        assert!(!https.permits("https:/x"));
        assert!(!https.permits(""));
        let development = InstallationTransport::Development;
        assert!(development.permits("http://localhost:8080/certs"));
        assert!(development.permits("https://login.test.example/certs"));
        assert!(!development.permits("file:///etc/certs"));
    }
}
