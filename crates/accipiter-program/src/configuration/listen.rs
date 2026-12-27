//! Where a door listens: `listen`, or `listen_address` with `listen_port`, in its section, such as
//! `doors.api` (API-2.2, ADM-10.7).

use std::net::{IpAddr, SocketAddr};

use toml::{Table, Value};

use super::merged::Found;
use super::problem::Problem;

/// The address and port in one key.
const LISTEN: &str = "listen";

/// The IP address of the pair.
const ADDRESS: &str = "listen_address";

/// The port of the pair, from 1 to 65535.
const PORT: &str = "listen_port";

/// Every problem of the presence of the three keys of `section`, whose dotted key is `door`, and,
/// when the door is `enabled`, of their values.
pub fn findings(section: &Table, door: &str, enabled: bool, found: &mut Vec<Found>) {
    let mut report = |key: &str, problem| found.push((format!("{door}.{key}"), problem));
    let [listen, address, port] = [LISTEN, ADDRESS, PORT].map(|key| section.get(key));
    if listen.is_some() && (address.is_some() || port.is_some()) {
        report(LISTEN, Problem::ValueNotAllowed);
        return;
    }
    match (address, port) {
        (Some(_), None) => report(PORT, Problem::Required),
        (None, Some(_)) => report(ADDRESS, Problem::Required),
        _ => {}
    }
    if !enabled {
        return;
    }
    if listen.is_none() && address.is_none() && port.is_none() {
        report(LISTEN, Problem::Required);
    }
    if listen.is_some_and(|listen| socket_address(listen).is_none()) {
        report(LISTEN, Problem::ValueNotAllowed);
    }
    if address.is_some_and(|address| ip_address(address).is_none()) {
        report(ADDRESS, Problem::ValueNotAllowed);
    }
    if port.is_some_and(|port| port_number(port).is_none()) {
        report(PORT, Problem::ValueNotAllowed);
    }
}

/// Where the door of `section` listens, with the key that holds its IP address; `None` when the
/// keys have a problem of [`findings`].
pub fn listen(section: &Table) -> Option<(SocketAddr, &'static str)> {
    if let Some(listen) = section.get(LISTEN) {
        return Some((socket_address(listen)?, LISTEN));
    }
    let address = ip_address(section.get(ADDRESS)?)?;
    let port = port_number(section.get(PORT)?)?;
    Some((SocketAddr::new(address, port), ADDRESS))
}

fn socket_address(value: &Value) -> Option<SocketAddr> {
    value.as_str()?.parse().ok()
}

fn ip_address(value: &Value) -> Option<IpAddr> {
    value.as_str()?.parse().ok()
}

fn port_number(value: &Value) -> Option<u16> {
    u16::try_from(value.as_integer()?)
        .ok()
        .filter(|port| *port > 0)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read(text: &str, enabled: bool) -> (Vec<Found>, Option<(SocketAddr, &'static str)>) {
        let api: Table = text.parse().unwrap();
        let mut found = Vec::new();
        findings(&api, "doors.api", enabled, &mut found);
        (found, listen(&api))
    }

    fn problem(key: &str, problem: Problem) -> Vec<Found> {
        vec![(format!("doors.api.{key}"), problem)]
    }

    #[test]
    fn adm_10_7_the_pair_is_the_address_and_the_port() {
        for (address, expected) in [("127.0.0.1", "127.0.0.1:8443"), ("::", "[::]:8443")] {
            let text = format!("listen_address = \"{address}\"\nlisten_port = 8443\n");
            let (found, listen) = read(&text, true);
            assert_eq!(found, Vec::new());
            let expected = (expected.parse().unwrap(), "listen_address");
            assert_eq!(listen, Some(expected));
        }
    }

    #[test]
    fn adm_10_7_listen_with_either_key_of_the_pair_is_not_allowed() {
        for other in ["listen_address = \"127.0.0.1\"\n", "listen_port = 8443\n"] {
            let text = format!("listen = \"127.0.0.1:1\"\n{other}");
            for enabled in [true, false] {
                let (found, _) = read(&text, enabled);
                assert_eq!(found, problem("listen", Problem::ValueNotAllowed));
            }
        }
    }

    #[test]
    fn adm_10_7_one_key_of_the_pair_requires_the_other() {
        let (found, _) = read("listen_address = \"127.0.0.1\"\n", true);
        assert_eq!(found, problem("listen_port", Problem::Required));
        let (found, _) = read("listen_port = 8443\n", true);
        assert_eq!(found, problem("listen_address", Problem::Required));
        let (found, _) = read("", true);
        assert_eq!(found, problem("listen", Problem::Required));
        assert_eq!(read("", false).0, Vec::new());
    }

    #[test]
    fn adm_10_7_values_outside_their_form_are_not_allowed() {
        for address in ["localhost", "127.0.0.1:8443", ""] {
            let text = format!("listen_address = \"{address}\"\nlisten_port = 1\n");
            let expected = problem("listen_address", Problem::ValueNotAllowed);
            assert_eq!(read(&text, true), (expected, None));
        }
        for port in [0, -1, 65_536] {
            let text = format!("listen_address = \"127.0.0.1\"\nlisten_port = {port}\n");
            let expected = problem("listen_port", Problem::ValueNotAllowed);
            assert_eq!(read(&text, true), (expected, None));
        }
    }
}
