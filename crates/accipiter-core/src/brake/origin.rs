//! The network origin the brake counts by (IDN-11.7).

use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};

/// The bits of an IPv6 address that name its network: the /64 prefix (IDN-11.7).
const IPV6_NETWORK_MASK: u128 = !0 << 64;

/// A network origin: an IPv4 address, or the /64 prefix of an IPv6 address (IDN-11.7).
///
/// An IPv4-mapped IPv6 address (`::ffff:0:0/96`) counts as the IPv4 address it carries.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum NetworkOrigin {
    /// An IPv4 address counts alone.
    Address(Ipv4Addr),
    /// The addresses of one IPv6 /64 count together.
    Network(Ipv6Addr),
}

impl From<IpAddr> for NetworkOrigin {
    fn from(address: IpAddr) -> Self {
        match address.to_canonical() {
            IpAddr::V4(address) => Self::Address(address),
            IpAddr::V6(address) => {
                Self::Network(Ipv6Addr::from(u128::from(address) & IPV6_NETWORK_MASK))
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn idn_11_7_ipv6_addresses_of_one_64_are_one_origin() {
        let first: IpAddr = "2001:db8:1:2::1".parse().unwrap();
        let second: IpAddr = "2001:db8:1:2:ffff:ffff:ffff:ffff".parse().unwrap();
        let other: IpAddr = "2001:db8:1:3::1".parse().unwrap();
        assert_eq!(NetworkOrigin::from(first), NetworkOrigin::from(second));
        assert_ne!(NetworkOrigin::from(first), NetworkOrigin::from(other));
    }

    #[test]
    fn idn_11_7_ipv4_addresses_are_origins_alone() {
        let first = IpAddr::V4(Ipv4Addr::new(192, 0, 2, 1));
        let second = IpAddr::V4(Ipv4Addr::new(192, 0, 2, 2));
        assert_ne!(NetworkOrigin::from(first), NetworkOrigin::from(second));
    }

    #[test]
    fn idn_11_7_an_ipv4_mapped_address_counts_as_its_ipv4_address() {
        let mapped: IpAddr = "::ffff:192.0.2.1".parse().unwrap();
        let other_mapped: IpAddr = "::ffff:192.0.2.2".parse().unwrap();
        let plain = IpAddr::V4(Ipv4Addr::new(192, 0, 2, 1));
        assert_eq!(NetworkOrigin::from(mapped), NetworkOrigin::from(plain));
        assert_ne!(
            NetworkOrigin::from(mapped),
            NetworkOrigin::from(other_mapped)
        );
    }
}
