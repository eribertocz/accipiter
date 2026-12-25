//! The value of every key an installer does not write (ADM-10.12): the table "Defaults" of
//! `spec/behavior/admin/delivery.md`.
//!
//! The defaults are added to the merged table before its form is checked, so a key that took one
//! follows the same path as a declared key, and a key that is present keeps its rules.

use toml::{Table, Value};

use super::form::table_at;

/// `mergus.environment` when it is absent.
pub const MERGUS_ENVIRONMENT: &str = "prod";

/// The choices of the company: the table and the key of each, its default, and both as the start
/// of the replica names them.
fn company() -> [(&'static [&'static str], &'static str, Value, &'static str); 2] {
    [
        (
            &[],
            "business_time_zone",
            Value::from("UTC"),
            "business_time_zone = \"UTC\"",
        ),
        (
            &["audit"],
            "retention_days",
            Value::from(1825),
            "audit.retention_days = 1825",
        ),
    ]
}

/// The defaults of an issuer.
fn issuer() -> [(&'static str, Value); 3] {
    [
        ("user_type", Value::from("internal")),
        ("lane", Value::from("screen")),
        ("advertise", Value::from(true)),
    ]
}

/// The size cap of each place.
const SIZE_CAPS: [(&str, &str); 4] = [
    ("durable", "50GB"),
    ("seals", "5GB"),
    ("work", "50GB"),
    ("local_temp", "20GB"),
];

/// The general limits.
fn limits() -> [(&'static str, Value); 9] {
    [
        ("timeout_seconds", Value::from(30)),
        ("max_rows", Value::from(1_000_000)),
        ("max_result_bytes", Value::from("512MB")),
        ("requests_per_minute", Value::from(120)),
        ("concurrent_requests", Value::from(8)),
        ("workers", Value::from(2)),
        ("worker_memory", Value::from("1GB")),
        ("worker_threads", Value::from(2)),
        ("worker_temp", Value::from("4GB")),
    ]
}

/// Adds its default to every absent key of `table` that has one, and returns the choices of the
/// company that took theirs, each as `<key> = <value>`.
pub fn apply(table: &mut Table) -> Vec<String> {
    let mut chosen = Vec::new();
    for (path, key, value, text) in company() {
        if set(table, path, key, value) {
            chosen.push(text.to_owned());
        }
    }
    issuers(table);
    door(table);
    set(table, &["deployment"], "expected_replicas", Value::from(1));
    if table.contains_key("mergus") {
        let environment = Value::from(MERGUS_ENVIRONMENT);
        set(table, &["mergus"], "environment", environment);
    }
    for (place, cap) in SIZE_CAPS {
        set(table, &["storage", place], "max_bytes", Value::from(cap));
    }
    for (key, value) in limits() {
        set(table, &["limits", "defaults"], key, value);
    }
    chosen
}

/// Adds the defaults of each issuer.
fn issuers(table: &mut Table) {
    let issuers = table
        .get_mut("identity")
        .and_then(|identity| identity.get_mut("issuers"))
        .and_then(Value::as_array_mut);
    let tables = issuers
        .into_iter()
        .flatten()
        .filter_map(Value::as_table_mut);
    for declared in tables {
        for (key, value) in issuer() {
            set(declared, &[], key, value);
        }
    }
}

/// Turns the door on when it declares `listen_address` and `listen_port`; `listen` alone leaves it
/// off, as before 0.6.0, so that an upgrade never opens a door by itself. Gives it `direct` TLS when it has both
/// the certificate and its key; otherwise the mode stays required.
fn door(table: &mut Table) {
    let Some(api) = table_at(table, "doors").and_then(|doors| table_at(doors, "api")) else {
        return;
    };
    let listens = api.contains_key("listen_address") && api.contains_key("listen_port");
    let encrypts = table_at(api, "tls")
        .is_some_and(|tls| tls.contains_key("certificate") && tls.contains_key("private_key"));
    if listens {
        set(table, &["doors", "api"], "enabled", Value::from(true));
    }
    if encrypts {
        let mode = Value::from("direct");
        set(table, &["doors", "api", "tls"], "mode", mode);
    }
}

/// Sets `key` of the table at `path` to `value` when it is absent; whether it was.
fn set(table: &mut Table, path: &[&str], key: &str, value: Value) -> bool {
    let mut section = table;
    for name in path {
        let next = section
            .entry(*name)
            .or_insert_with(|| Value::Table(Table::new()));
        let Some(next) = next.as_table_mut() else {
            return false;
        };
        section = next;
    }
    if section.contains_key(key) {
        return false;
    }
    section.insert(key.to_owned(), value);
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    fn applied(text: &str) -> (Table, Vec<String>) {
        let mut table: Table = text.parse().unwrap();
        let chosen = apply(&mut table);
        (table, chosen)
    }

    #[test]
    fn adm_10_12_the_defaults_are_those_of_the_specification() {
        // An absolute path has a drive on Windows (OPS-2.8).
        let durable = if cfg!(windows) {
            "file:///C:/d"
        } else {
            "file:///d"
        };
        let (table, chosen) = applied(&format!(
            "[[identity.issuers]]\nid = \"a\"\n[doors.api]\nlisten_address = \"127.0.0.1\"\n\
             listen_port = 1\n\
             [doors.api.tls]\ncertificate = \"c\"\nprivate_key = \"secret:k\"\n\
             [mergus]\ncatalog_url = \"/catalog\"\n[storage.durable]\nurl = \"{durable}\"\n",
        ));
        let expected: Table = format!(
            "business_time_zone = \"UTC\"\n[audit]\nretention_days = 1825\n\
             [[identity.issuers]]\nid = \"a\"\nuser_type = \"internal\"\nlane = \"screen\"\n\
             advertise = true\n[doors.api]\nlisten_address = \"127.0.0.1\"\nlisten_port = 1\n\
             enabled = true\n\
             [doors.api.tls]\ncertificate = \"c\"\nprivate_key = \"secret:k\"\n\
             mode = \"direct\"\n[deployment]\nexpected_replicas = 1\n\
             [mergus]\ncatalog_url = \"/catalog\"\nenvironment = \"prod\"\n\
             [storage.durable]\nurl = \"{durable}\"\nmax_bytes = \"50GB\"\n\
             [storage.seals]\nmax_bytes = \"5GB\"\n[storage.work]\nmax_bytes = \"50GB\"\n\
             [storage.local_temp]\nmax_bytes = \"20GB\"\n\
             [limits.defaults]\ntimeout_seconds = 30\nmax_rows = 1000000\n\
             max_result_bytes = \"512MB\"\nrequests_per_minute = 120\nconcurrent_requests = 8\n\
             workers = 2\nworker_memory = \"1GB\"\nworker_threads = 2\nworker_temp = \"4GB\"\n"
        )
        .parse()
        .unwrap();
        assert_eq!(table, expected);
        assert_eq!(
            chosen,
            [
                "business_time_zone = \"UTC\"",
                "audit.retention_days = 1825"
            ]
        );
        let mut again = table.clone();
        assert_eq!(apply(&mut again), Vec::<String>::new());
        assert_eq!(again, table, "a key that is present is not changed");
    }

    #[test]
    fn adm_10_12_a_default_with_a_condition_needs_it() {
        let (table, _) = applied(
            "[doors.api]\nlisten = \"127.0.0.1:1\"\n[doors.api.tls]\ncertificate = \"c\"\n\
             [storage.durable]\nurl = \"s3://durable\"\n",
        );
        let api = table["doors"]["api"].as_table().unwrap();
        assert!(
            !api.contains_key("enabled"),
            "only the pair turns the door on"
        );
        assert!(api["tls"].get("mode").is_none(), "the key is absent");
        assert_eq!(
            table["deployment"]["expected_replicas"].as_integer(),
            Some(1),
            "whatever the places are (ADM-2.9e)"
        );
        assert!(!table.contains_key("mergus"), "the section stays absent");
    }
}
