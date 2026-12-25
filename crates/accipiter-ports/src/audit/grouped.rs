//! What the audit log records without one record per request: the rejections grouped per origin
//! and per minute (AUD-2.3), and the `security` events (AUD-2.1, AUD-2.2).

use std::fmt;
use std::net::{IpAddr, Ipv6Addr};

use super::RequestContext;
use crate::{DroppedScope, IssuerId};

/// The bits of an IPv6 address that name its network: the /64 prefix (IDN-11.7).
const IPV6_NETWORK_MASK: u128 = !0 << 64;

/// The network origin of a request as the brake counts it (IDN-11.7): an IPv4 address, or the
/// /64 prefix of an IPv6 address; an IPv4-mapped IPv6 address is the IPv4 address it carries.
/// It is written `192.0.2.1` or `2001:db8:1:2::/64` (AUD-2.3).
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct RejectionOrigin(String);

impl RejectionOrigin {
    /// The network origin of `address`.
    #[must_use]
    pub fn of(address: IpAddr) -> Self {
        match address.to_canonical() {
            IpAddr::V4(address) => Self(address.to_string()),
            IpAddr::V6(address) => {
                let network = Ipv6Addr::from(u128::from(address) & IPV6_NETWORK_MASK);
                Self(format!("{network}/64"))
            }
        }
    }

    /// Its text.
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for RejectionOrigin {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(&self.0)
    }
}

/// A request rejected by the brake of IDN-11.7 or by a per-minute limit: it is counted in the
/// record of its origin, code and UTC minute, never recorded alone (AUD-2.3).
#[derive(Debug, Clone, PartialEq)]
pub struct GroupedRejection {
    /// The request, whose `purpose` the grouped record carries.
    pub context: RequestContext,
    /// Its network origin.
    pub origin: RejectionOrigin,
    /// Its exact code: `ACC_IDN_TOO_MANY_FAILURES` or `ACC_LIM_RATE`.
    pub code: &'static str,
}

/// A `security` event: not the outcome of one request (AUD-2.1, AUD-2.2).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SecurityRecord {
    /// An origin became braked (IDN-11.7): `asked.action = "brake"`.
    Brake {
        /// Its network origin.
        origin: RejectionOrigin,
    },
    /// The scopes of a token were reduced to the ceiling of its issuer (IDN-6.3):
    /// `asked.action = "scope_above_ceiling"`.
    ScopeAboveCeiling {
        /// The issuer.
        issuer_id: IssuerId,
        /// The dropped scopes, in the order of the token.
        scopes_dropped: Vec<DroppedScope>,
    },
    /// An entry of the shared cache did not verify (CCH-4.3):
    /// `asked.action = "cache_entry_corrupt"` and no other member, so that it says nothing of the
    /// data.
    CacheEntryCorrupt,
}

#[cfg(test)]
mod tests {
    use super::*;

    fn origin(text: &str) -> String {
        RejectionOrigin::of(text.parse().unwrap()).to_string()
    }

    #[test]
    fn aud_2_3_the_origin_is_the_network_origin_of_the_brake() {
        assert_eq!(origin("192.0.2.1"), "192.0.2.1");
        assert_eq!(origin("::ffff:192.0.2.1"), "192.0.2.1");
        assert_eq!(origin("2001:db8:1:2:aaaa::7"), "2001:db8:1:2::/64");
        assert_eq!(
            origin("2001:db8:1:2:ffff:ffff:ffff:ffff"),
            "2001:db8:1:2::/64"
        );
    }
}
