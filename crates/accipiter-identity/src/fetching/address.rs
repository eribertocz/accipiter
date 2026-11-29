//! Which issuer addresses may be requested: HTTPS only, except in development mode (IDN-2.4).

/// Whether Accipiter runs in development mode (IDN-12), as the caller knows it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DevelopmentMode {
    /// Every issuer address MUST use HTTPS.
    Disabled,
    /// Issuer addresses may also use plain HTTP.
    Enabled,
}

/// Whether `prefix` starts `address`, ignoring ASCII case, as URI schemes are compared.
fn has_scheme(address: &str, prefix: &str) -> bool {
    address
        .get(..prefix.len())
        .is_some_and(|start| start.eq_ignore_ascii_case(prefix))
}

impl DevelopmentMode {
    /// Whether `address` may be requested in this mode (IDN-2.4).
    pub(crate) fn permits(self, address: &str) -> bool {
        has_scheme(address, "https://") || (self == Self::Enabled && has_scheme(address, "http://"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn idn_2_4_only_https_outside_development_mode() {
        let disabled = DevelopmentMode::Disabled;
        assert!(disabled.permits("https://login.test.example/certs"));
        assert!(disabled.permits("HTTPS://login.test.example/certs"));
        assert!(!disabled.permits("http://login.test.example/certs"));
        assert!(!disabled.permits("ftp://login.test.example/certs"));
        assert!(!disabled.permits("https:/x"));
        assert!(!disabled.permits(""));
        let enabled = DevelopmentMode::Enabled;
        assert!(enabled.permits("http://localhost:8080/certs"));
        assert!(enabled.permits("https://login.test.example/certs"));
        assert!(!enabled.permits("file:///etc/certs"));
    }
}
