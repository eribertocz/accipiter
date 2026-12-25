//! Which transport an installation has, read once from its own address, and so which addresses of
//! its issuers may be requested (API-2.2a, IDN-2.4, IDN-2.4c, IDN-12.4).

use hyper::Uri;

/// The start of the address of an installation with plain HTTP on one computer, up to its port
/// (API-2.2a).
const ONE_COMPUTER: &str = "http://localhost:";

/// The hosts of an issuer on the same computer (IDN-2.4c).
const LOCAL_HOSTS: [&str; 3] = ["localhost", "127.0.0.1", "[::1]"];

/// The transport of an installation. Every check that depends on it asks this value.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum InstallationTransport {
    /// Every address uses HTTPS.
    Https,
    /// Plain HTTP on one computer (API-2.2a): issuers on this computer may also use plain HTTP
    /// (IDN-2.4c).
    OneComputer,
    /// Development mode (IDN-12): issuer addresses may also use plain HTTP.
    Development,
}

/// Whether `prefix` starts `address`, ignoring ASCII case, as URI schemes are compared.
fn has_scheme(address: &str, prefix: &str) -> bool {
    address
        .get(..prefix.len())
        .is_some_and(|start| start.eq_ignore_ascii_case(prefix))
}

/// Whether `address` uses plain HTTP.
pub(crate) fn is_plain_http(address: &str) -> bool {
    has_scheme(address, "http://")
}

/// Whether `resource` is `http://localhost:<port>` with an optional path, where `<port>` is
/// `door`, the port of the API door (API-2.2a). It has no query, no fragment and no trailing
/// slash (IDN-11.2).
fn asks_for_one_computer(resource: &str, door: Option<u16>) -> bool {
    let Some(rest) = resource.strip_prefix(ONE_COMPUTER) else {
        return false;
    };
    let port = rest.split('/').next().unwrap_or_default();
    door.is_some_and(|door| port == door.to_string())
        && !rest.contains(['?', '#'])
        && !rest.ends_with('/')
}

/// Whether the host of `address` is this computer (IDN-2.4c). The address is read as the client
/// that requests it reads it; one with user information is refused.
fn is_on_this_computer(address: &str) -> bool {
    let Ok(uri) = address.parse::<Uri>() else {
        return false;
    };
    let named = uri.host().is_some_and(|host| {
        LOCAL_HOSTS
            .iter()
            .any(|local| host.eq_ignore_ascii_case(local))
    });
    let user = uri
        .authority()
        .is_some_and(|authority| authority.as_str().contains('@'));
    named && !user
}

impl InstallationTransport {
    /// The transport of an installation whose address is `resource` (`identity.resource`), whose
    /// API door listens on the port `door`, and that asks for development mode with `dev_issuer`.
    /// In development mode the address asks for nothing: it stays an HTTPS address (API-2.2a,
    /// IDN-12.4).
    #[must_use]
    pub fn read(resource: &str, dev_issuer: bool, door: Option<u16>) -> Self {
        if dev_issuer {
            Self::Development
        } else if asks_for_one_computer(resource, door) {
            Self::OneComputer
        } else {
            Self::Https
        }
    }

    /// Whether the address `address` of an issuer may be requested (IDN-2.4, IDN-2.4c).
    pub(crate) fn permits(self, address: &str) -> bool {
        has_scheme(address, "https://")
            || (is_plain_http(address)
                && match self {
                    Self::Https => false,
                    Self::OneComputer => is_on_this_computer(address),
                    Self::Development => true,
                })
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
        assert!(!https.permits("http://localhost:8445/certs"));
        assert!(!https.permits("ftp://login.test.example/certs"));
        assert!(!https.permits("https:/x"));
        assert!(!https.permits(""));
        let development = InstallationTransport::Development;
        assert!(development.permits("http://localhost:8080/certs"));
        assert!(development.permits("https://login.test.example/certs"));
        assert!(!development.permits("file:///etc/certs"));
    }

    #[test]
    fn idn_2_4c_plain_http_only_to_the_three_names_of_this_computer() {
        let one_computer = InstallationTransport::OneComputer;
        for accepted in [
            "https://login.test.example/certs",
            "http://localhost",
            "http://localhost:8445/realms/a",
            "HTTP://LOCALHOST:8445",
            "http://127.0.0.1:8445/certs",
            "http://[::1]:8445/certs",
        ] {
            assert!(one_computer.permits(accepted), "{accepted}");
        }
        for refused in [
            "http://login.test.example",
            "http://192.0.2.1/certs",
            "http://127.0.0.2:8445",
            "http://0.0.0.0:8445",
            "http://[::]:8445",
            "http://[::ffff:127.0.0.1]:8445",
            "http://localhost.test.example",
            "http://localhost.:8445",
            "http://localhost@login.test.example/",
            "http://login.test.example@localhost/",
            "http://localhost:8445 /",
            "http://",
            "ftp://localhost",
        ] {
            assert!(!one_computer.permits(refused), "{refused}");
        }
    }

    #[test]
    fn api_2_2a_only_the_address_of_the_door_asks_for_plain_http() {
        let read = |resource| InstallationTransport::read(resource, false, Some(8443));
        for resource in ["http://localhost:8443", "http://localhost:8443/data/a"] {
            assert_eq!(read(resource), InstallationTransport::OneComputer);
            let development = InstallationTransport::read(resource, true, Some(8443));
            assert_eq!(development, InstallationTransport::Development);
            let no_door = InstallationTransport::read(resource, false, None);
            assert_eq!(no_door, InstallationTransport::Https);
        }
        for resource in [
            "https://localhost:8443",
            "http://localhost",
            "http://localhost:",
            "http://localhost:8444",
            "http://localhost:08443",
            "http://localhost:84430",
            "http://localhost:8443/",
            "http://localhost:8443/data/",
            "http://localhost:8443?a",
            "http://localhost:8443#a",
            "http://localhost:8443/a?b",
            "http://127.0.0.1:8443",
            "http://[::1]:8443",
            "http://a@localhost:8443",
            "http://my-computer:8443",
            "HTTP://localhost:8443",
        ] {
            assert_eq!(read(resource), InstallationTransport::Https, "{resource}");
        }
        let eighty = InstallationTransport::read("http://localhost:80", false, Some(80));
        assert_eq!(eighty, InstallationTransport::OneComputer);
        let unwritten = InstallationTransport::read("http://localhost", false, Some(80));
        assert_eq!(unwritten, InstallationTransport::Https);
    }
}
