//! The network origin of a request, for the brake (API-2.10, IDN-11.7).

use std::net::{IpAddr, SocketAddr};

use axum::http::HeaderMap;

use crate::settings::ForwardedForHeader;

/// The network origin: the last address of `forwarded_for` when it is set (only with
/// `tls.mode = "upstream"`) and that address is an IP address; otherwise the address of the
/// connection `peer` (API-2.10).
#[must_use]
pub fn network_origin(
    headers: &HeaderMap,
    forwarded_for: Option<&ForwardedForHeader>,
    peer: SocketAddr,
) -> IpAddr {
    forwarded_for
        .and_then(|header| {
            headers
                .get_all(header.name())
                .iter()
                .next_back()?
                .to_str()
                .ok()?
                .rsplit(',')
                .next()?
                .trim()
                .parse()
                .ok()
        })
        .unwrap_or_else(|| peer.ip())
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::http::HeaderValue;
    use std::net::Ipv4Addr;

    const PEER: SocketAddr = SocketAddr::new(IpAddr::V4(Ipv4Addr::new(10, 0, 0, 1)), 4000);

    fn forwarded(values: &[&str]) -> HeaderMap {
        let mut headers = HeaderMap::new();
        for value in values {
            headers.append("x-forwarded-for", HeaderValue::from_str(value).unwrap());
        }
        headers
    }

    #[test]
    fn api_2_10_the_last_forwarded_address_is_the_origin() {
        let header = ForwardedForHeader::new("X-Forwarded-For").unwrap();
        let headers = forwarded(&["203.0.113.9", "198.51.100.1, 2001:db8::7"]);
        let origin = network_origin(&headers, Some(&header), PEER);
        assert_eq!(origin, "2001:db8::7".parse::<IpAddr>().unwrap());
    }

    #[test]
    fn api_2_10_otherwise_the_connection_address_is_the_origin() {
        let header = ForwardedForHeader::new("X-Forwarded-For").unwrap();
        let headers = forwarded(&["198.51.100.1, unknown"]);
        assert_eq!(network_origin(&headers, Some(&header), PEER), PEER.ip());
        assert_eq!(
            network_origin(&forwarded(&[]), Some(&header), PEER),
            PEER.ip()
        );
        let headers = forwarded(&["198.51.100.1"]);
        assert_eq!(network_origin(&headers, None, PEER), PEER.ip());
    }
}
