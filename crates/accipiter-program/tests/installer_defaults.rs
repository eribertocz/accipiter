//! A configuration that holds only the keys an installer writes, run by the real binary: every
//! other key takes its default (ADM-10.12), and the Mergus catalog is a local directory or absent
//! (ADM-10.13).

#[cfg(test)]
mod common;

use std::net::TcpStream;

use common::installation::{Installation, text_of};
use common::served::{Ended, Served};
use common::{messages_of, without_lines};

const CHECK: [&str; 3] = ["check", "--config", "accipiter.toml"];

/// What `check` prints for `installation`.
#[cfg(test)]
fn check(installation: &Installation) -> String {
    without_lines(&installation.run(&CHECK).stdout)
}

/// The report of the one problem `message` of `rule` on `key`.
#[cfg(test)]
fn problem(key: &str, message: &str, rule: &str) -> String {
    format!("accipiter.toml: {key}: {message} ({rule})\nACC_ADM_CONFIG_INVALID\n")
}

/// Starts `installation`, sees that `/readyz` answers 200, and stops it.
#[cfg(test)]
fn ready_then_stopped(installation: &Installation) -> Ended {
    let served = Served::start(installation);
    let probe = installation.run(&["probe", "--config", "accipiter.toml"]);
    assert_eq!(probe.status, 0, "it is ready");
    let ended = served.stop();
    assert_eq!(ended.status, Some(0), "{}", ended.stderr);
    ended
}

#[test]
fn adm_10_12_only_the_keys_of_an_installer_start_a_ready_replica() {
    let mut installation = Installation::minimal("defaults");
    assert_eq!(check(&installation), "ok\n");
    let ended = ready_then_stopped(&installation);
    let named = "default values: business_time_zone = \"UTC\", audit.retention_days = 1825";
    assert_eq!(
        messages_of(&ended.stdout),
        format!("{named}\nstarted\nstopping\nstopped\n")
    );
    let zone = "business_time_zone = \"America/La_Paz\"\n";
    installation.configuration.insert_str(0, zone);
    installation.change("[audit]\n", "[audit]\nretention_days = 90\n");
    let ended = ready_then_stopped(&installation);
    assert_eq!(messages_of(&ended.stdout), "started\nstopping\nstopped\n");
}

#[test]
fn adm_10_12_case_17a_listen_without_enabled_keeps_the_door_off() {
    let mut installation = Installation::new("listen-without-enabled");
    let address = installation.address;
    let pair = format!(
        "enabled = true\nlisten_address = \"{}\"\nlisten_port = {}\n",
        address.ip(),
        address.port()
    );
    installation.change(&pair, &format!("listen = \"{address}\"\n"));
    assert_eq!(check(&installation), "ok\n");
    let served = Served::start(&installation);
    assert!(TcpStream::connect(address).is_err(), "the door is off");
    let ended = served.stop();
    assert_eq!(ended.status, Some(0), "{}", ended.stderr);
    installation.change("listen = ", "enabled = true\nlisten = ");
    let served = Served::start(&installation);
    assert!(TcpStream::connect(address).is_ok(), "the key turns it on");
    assert_eq!(served.stop().status, Some(0));
}

#[test]
fn adm_10_12_a_key_that_is_present_keeps_its_rules() {
    let mut installation = Installation::minimal("defaults-present");
    let limits = "[limits.defaults]\nmax_rows = 0\n";
    installation.configuration.push_str(limits);
    installation.configure();
    let expected = problem("limits.defaults.max_rows", "value not allowed", "ADM-2.3");
    assert_eq!(check(&installation), expected);
    installation.change(limits, "");
    let key = format!(
        "private_key = {{ file = \"{}\" }}\n",
        text_of(&installation.secret_file("tls"))
    );
    installation.change(&key, "");
    let expected = problem("doors.api.tls.mode", "required", "ADM-2.9");
    assert_eq!(check(&installation), expected);
}

#[test]
fn adm_10_13_the_catalog_is_a_local_directory_without_credentials() {
    let mut installation = Installation::minimal("local-catalog");
    let root = text_of(installation.root());
    let address = format!("file:///{}/catalog", root.trim_start_matches('/'));
    let mut url = format!("{root}/catalog");
    let section = format!("[mergus]\ncatalog_url = \"{url}\"\n");
    installation.configuration.push_str(&section);
    installation.configure();
    assert_eq!(check(&installation), "ok\n");
    // The directory is missing: a catalog that does not answer.
    ready_then_stopped(&installation);
    installation.change(&format!("\"{url}\""), &format!("\"{address}\""));
    url = address;
    assert_eq!(check(&installation), "ok\n");
    let credentials = format!(
        "credentials = {{ file = \"{}\" }}\n",
        text_of(&installation.secret_file("mergus"))
    );
    installation.configuration.push_str(&credentials);
    installation.configure();
    let expected = problem("mergus.credentials", "value not allowed", "ADM-2.3");
    assert_eq!(check(&installation), expected);
    installation.change(&credentials, "");
    installation.change(&url, "s3://mergus-catalog");
    let report = check(&installation);
    for key in [
        "mergus.credentials",
        "storage.s3.endpoint",
        "storage.s3.region",
    ] {
        let line = format!("accipiter.toml: {key}: required (ADM-2.9)\n");
        assert!(report.contains(&line), "{report}");
    }
}

// Covers: behavior/admin/delivery.md#23
#[test]
fn adm_10_14_the_place_of_mergus_is_given_in_place_of_its_catalog() {
    let mut installation = Installation::minimal("mergus-location");
    let gold = format!("{}/gold", text_of(installation.root()));
    let location = format!("location = \"{gold}\"\n");
    let section = format!("[mergus]\n{location}");
    installation.configuration.push_str(&section);
    installation.configure();
    assert_eq!(check(&installation), "ok\n");
    ready_then_stopped(&installation);

    let both = format!("{location}catalog_url = \"{gold}/catalog\"\n");
    installation.change(&location, &both);
    let expected = problem("mergus.location", "value not allowed", "ADM-2.3");
    assert_eq!(check(&installation), expected);
    installation.change(&both, "environment = \"prod\"\n");
    let report = check(&installation);
    let line = "accipiter.toml: mergus.catalog_url: required (ADM-2.9)\n";
    assert!(report.contains(line), "{report}");
}

// Covers: behavior/limits/lanes-and-fairness.md#6
#[test]
fn lim_2_6_a_replica_whose_memory_exceeds_its_budget_does_not_start() {
    let mut installation = Installation::minimal("memory-budget");
    let budget = "[limits]\ntotal_memory_budget = \"1GB\"\n";
    installation.configuration.push_str(budget);
    installation.configure();
    let refused = "ACC_LIM_MEMORY_BUDGET: The declared memory exceeds the budget.\n";
    let report = check(&installation);
    assert!(report.contains("limits.total_memory_budget"), "{report}");
    assert!(report.contains("ACC_LIM_MEMORY_BUDGET"), "{report}");
    let started = installation.run(&["serve", "--config", "accipiter.toml"]);
    assert_eq!(started.status, 1, "{}", started.stderr);
    let told = messages_of(&started.stdout);
    assert!(told.ends_with(refused), "{told}");
    assert!(!told.contains("started"), "{told}");

    installation.change("\"1GB\"", "\"64GB\"");
    assert_eq!(check(&installation), "ok\n");
    let ended = ready_then_stopped(&installation);
    assert!(!ended.stderr.contains("memory"), "{}", ended.stderr);
    installation.change(&budget.replace("1GB", "64GB"), "");
    let ended = ready_then_stopped(&installation);
    // What the defaults declare: the processes of `screen` and the reserve of the main process.
    let sum = "memory of the worker processes, the main process and the cache: ";
    let told = messages_of(&ended.stderr);
    let told = told.lines().find_map(|line| line.strip_prefix(sum));
    let bytes = told.and_then(|told| told.strip_suffix(" bytes"));
    let bytes: u64 = bytes
        .unwrap_or_else(|| panic!("{}", ended.stderr))
        .parse()
        .unwrap();
    assert_eq!(bytes, 3 << 30);
}

// Covers: behavior/limits/lanes-and-fairness.md#20
// Covers: behavior/limits/lanes-and-fairness.md#23
#[test]
fn lim_2_2b_and_2_4b_check_names_the_lanes_that_are_not_available() {
    let mut installation = Installation::minimal("lanes-not-available");
    let roles = "roles_claim = \"roles\"\n";
    let warm = format!("{roles}lane = \"warm\"\n");
    installation.change(roles, &warm);
    let report = check(&installation);
    assert!(
        report.contains(
            "lane: value not allowed, expected one of: agents, external, screen (ADM-2.3)"
        ),
        "{report}"
    );
    installation.change(&warm, roles);
    let warm = "[limits.lanes.warm]\nworkers = 1\n";
    installation.configuration.push_str(warm);
    installation.configure();
    let report = check(&installation);
    assert!(
        report.contains("limits.lanes.warm: not yet available"),
        "{report}"
    );
    installation.change("[limits.lanes.warm]", "[limits.lanes.emergency]");
    let report = check(&installation);
    assert!(
        report.contains(
            "limits.lanes.emergency: unknown key, expected one of: agents, external, screen (ADM-2.3)"
        ),
        "{report}"
    );
}
