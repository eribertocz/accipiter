//! What the clients of a replica may take of it, in `[limits]`: `max_in_flight_requests`
//! (LIM-10.1) and `slow_client_idle_seconds` (LIM-7.3).

use std::time::Duration;

use accipiter_core::ClientLimits;
use toml::{Table, Value};

use super::form::table_at;

/// The limits of the clients of `table`, a configuration whose ranges were checked, with the
/// default of every absent key.
pub fn client_limits(table: &Table) -> ClientLimits {
    let value = |key: &str| {
        let given = table_at(table, "limits").and_then(|section| section.get(key));
        given
            .and_then(Value::as_integer)
            .and_then(|value| u32::try_from(value).ok())
    };
    let default = ClientLimits::default();
    ClientLimits {
        max_in_flight_requests: value("max_in_flight_requests")
            .unwrap_or(default.max_in_flight_requests),
        slow_client_idle: value("slow_client_idle_seconds")
            .map_or(default.slow_client_idle, |seconds| {
                Duration::from_secs(u64::from(seconds))
            }),
        grace: default.grace,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read(text: &str) -> ClientLimits {
        client_limits(&text.parse::<Table>().unwrap())
    }

    #[test]
    fn lim_10_1_and_lim_7_3_the_limits_of_the_clients_are_those_declared_or_their_defaults() {
        let limits = |max_in_flight_requests, seconds| ClientLimits {
            max_in_flight_requests,
            slow_client_idle: Duration::from_secs(seconds),
            ..ClientLimits::default()
        };
        assert_eq!(read(""), limits(2000, 60));
        assert_eq!(
            read("[limits]\nmax_in_flight_requests = 16"),
            limits(16, 60)
        );
        assert_eq!(
            read("[limits]\nslow_client_idle_seconds = 5"),
            limits(2000, 5)
        );
    }
}
