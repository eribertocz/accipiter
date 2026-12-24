//! Requests in plain HTTP that never leave this computer (IDN-2.4c, ADM-1.4).
//!
//! The name of a host is resolved first and only its loopback addresses are kept. The request then
//! goes to one of them by its number, so nothing resolves the name again, and it names the original
//! host in its `Host` header.

use std::net::{SocketAddr, ToSocketAddrs as _};

use hyper::Uri;
use hyper::header::HeaderValue;

/// The port of an address that names none.
const HTTP_PORT: u16 = 80;

/// The addresses of a host with a port; none when it is unknown.
pub(crate) type Resolve = fn(&str, u16) -> Vec<SocketAddr>;

/// Where one request to this computer may connect.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LoopbackTarget {
    /// The address of the request, with the number of a loopback address as its host.
    pub uri: Uri,
    /// The `Host` header: the host and the port of the original address.
    pub host: HeaderValue,
}

/// The addresses the system gives for `host`.
pub(crate) fn system(host: &str, port: u16) -> Vec<SocketAddr> {
    (host, port)
        .to_socket_addrs()
        .map_or_else(|_| Vec::new(), Iterator::collect)
}

/// Where a request to the `http://` address `address` may connect, in the order to try: the
/// loopback addresses its host resolves to, IPv4 first, none when it has none. Windows gives `::1`
/// first for `localhost` and takes about two seconds to refuse a connection where nothing listens,
/// which every request to a server of `127.0.0.1` would wait. The name is resolved on a blocking
/// thread of the current runtime.
pub async fn loopback_targets(address: &str) -> Vec<LoopbackTarget> {
    resolved_targets(address, system).await
}

/// [`loopback_targets`], with the addresses that `resolve` gives.
pub(crate) async fn resolved_targets(address: &str, resolve: Resolve) -> Vec<LoopbackTarget> {
    let Some((uri, host)) = parsed(address) else {
        return Vec::new();
    };
    let port = uri.port_u16().unwrap_or(HTTP_PORT);
    let name = uri.host().unwrap_or_default();
    let name = name
        .trim_start_matches('[')
        .trim_end_matches(']')
        .to_owned();
    let addresses = tokio::task::spawn_blocking(move || resolve(&name, port)).await;
    let mut addresses = addresses.unwrap_or_default();
    addresses.retain(|resolved| resolved.ip().is_loopback());
    addresses.sort_by_key(SocketAddr::is_ipv6);
    addresses
        .into_iter()
        .filter_map(|resolved| {
            Some(LoopbackTarget {
                uri: directed(&uri, resolved)?,
                host: host.clone(),
            })
        })
        .collect()
}

/// The address `address` and its `Host` header; `None` when it is not one.
fn parsed(address: &str) -> Option<(Uri, HeaderValue)> {
    let uri: Uri = address.parse().ok()?;
    let host = HeaderValue::from_str(uri.authority()?.as_str()).ok()?;
    Some((uri, host))
}

/// `uri` with `address` in place of its host and port.
fn directed(uri: &Uri, address: SocketAddr) -> Option<Uri> {
    let path = uri.path_and_query().map_or("/", |path| path.as_str());
    Uri::builder()
        .scheme("http")
        .authority(address.to_string())
        .path_and_query(path)
        .build()
        .ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn targets(address: &str, resolve: Resolve) -> Vec<(String, String)> {
        let runtime = tokio::runtime::Builder::new_current_thread().build();
        runtime
            .unwrap()
            .block_on(resolved_targets(address, resolve))
            .into_iter()
            .map(|target| {
                let host = target.host.to_str().unwrap().to_owned();
                (target.uri.to_string(), host)
            })
            .collect()
    }

    #[test]
    fn idn_2_4c_only_the_loopback_addresses_of_a_host_are_kept_ipv4_first() {
        let mixed: Resolve = |_, port| {
            let numbers = ["192.0.2.1", "::1", "0.0.0.0", "127.0.0.1"];
            numbers
                .map(|ip| SocketAddr::new(ip.parse().unwrap(), port))
                .to_vec()
        };
        let host = "localhost:8445".to_owned();
        assert_eq!(
            targets("http://localhost:8445/keys?a=1", mixed),
            [
                ("http://127.0.0.1:8445/keys?a=1".to_owned(), host.clone()),
                ("http://[::1]:8445/keys?a=1".to_owned(), host),
            ]
        );
    }

    #[test]
    fn idn_2_4c_a_host_without_a_loopback_address_has_no_target() {
        let elsewhere: Resolve = |_, port| vec![SocketAddr::from(([192, 0, 2, 1], port))];
        assert_eq!(targets("http://localhost:8445/", elsewhere), []);
        let unknown: Resolve = |_, _| Vec::new();
        assert_eq!(targets("http://localhost:8445/", unknown), []);
        assert_eq!(targets("http://192.0.2.1/", system), []);
        assert_eq!(targets("not an address", system), []);
    }

    #[test]
    fn idn_2_4c_the_number_of_a_loopback_address_is_its_own_target() {
        for (address, target, host) in [
            ("http://127.0.0.1", "http://127.0.0.1:80/", "127.0.0.1"),
            ("http://[::1]:9/a", "http://[::1]:9/a", "[::1]:9"),
        ] {
            let expected = (target.to_owned(), host.to_owned());
            assert_eq!(targets(address, system), [expected]);
        }
    }
}
