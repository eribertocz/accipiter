//! Integration tests of `accipiter check` (ADM-2.1 to ADM-2.11, ADM-1.5, ADM-1.6).

#[cfg(test)]
mod common;

use common::{
    BUSINESS_TIME_ZONE, GENERAL_LIMITS, MERGUS_CATALOG, SECRETS_DIRECTORY, STARTUP_TABLES, Scratch,
    fixtures, reference_blocks, run, run_in, run_with,
};

const INVALID: &str = "ACC_ADM_CONFIG_INVALID\n";

/// What an unknown key of `[doors.api]` is answered with (ADM-2.11a).
const UNKNOWN_IN_THE_DOOR: &str = "unknown key, expected one of: allowed_origins, \
     batch_max_requests, batch_result_ttl_seconds, buffer_before_first_byte, enabled, listen, \
     listen_address, listen_port, request_status_ttl_seconds, tls";

/// What an unknown key of `[[identity.issuers]]` is answered with (ADM-2.11a).
const UNKNOWN_IN_AN_ISSUER: &str = "unknown key, expected one of: \
    advertise, agent_clients, algorithms, allow_external_machines, attributes, \
    clock_tolerance_seconds, expected_audience, id, introspection, issuer, jwks_uri, lane, \
    machine_claim, machine_claim_prefix, machine_clients, max_scopes, \
    max_token_lifetime_seconds, require_at_jwt, roles_allow, roles_claim, roles_map, scope_claim, \
    scopes_in_both_claims, sender_constraint, user_type";

// Covers: behavior/admin/configuration.md#18
#[test]
fn adm_2_3_misspelled_key_is_unknown_and_names_file_and_key() {
    let result = run(&["check", "--config", "misspelled_key.toml"]);
    assert_eq!(
        result.stdout,
        format!(
            "misspelled_key.toml:2: doors.api.enabeld: {UNKNOWN_IN_THE_DOOR} (ADM-2.3)\n{INVALID}"
        )
    );
    assert_eq!(result.status, 1);
}

#[test]
fn adm_2_3_file_that_is_not_toml_is_reported() {
    let result = run(&["check", "--config", "not_toml.toml"]);
    assert_eq!(
        result.stdout,
        format!("not_toml.toml:1: -: not valid TOML (ADM-2.3)\n{INVALID}")
    );
    assert_eq!(result.status, 1);
}

#[test]
fn adm_2_2_plain_value_where_reference_shows_secret_is_invalid() {
    let result = run(&["check", "--config", "plain_secret.toml"]);
    assert_eq!(
        result.stdout,
        format!(
            "plain_secret.toml:2: sessions.signing_key: secret reference required (ADM-2.2)\n{INVALID}"
        )
    );
    assert_eq!(result.status, 1);
}

#[test]
fn adm_2_2_secret_reference_in_another_key_is_not_allowed() {
    let result = run(&["check", "--config", "secret_not_allowed.toml"]);
    assert_eq!(
        result.stdout,
        format!(
            "secret_not_allowed.toml:2: doors.api.listen: secret reference not allowed (ADM-2.2)\n{INVALID}"
        )
    );
    assert_eq!(result.status, 1);
}

#[test]
fn adm_2_9_number_where_string_is_shown_has_wrong_type() {
    let result = run(&["check", "--config", "number_for_string.toml"]);
    assert_eq!(
        result.stdout,
        format!(
            "number_for_string.toml:2: doors.api.listen: wrong type, expected string (ADM-2.9)\n{INVALID}"
        )
    );
}

#[test]
fn adm_2_9_list_element_of_wrong_type_is_reported_with_its_index() {
    let result = run(&["check", "--config", "wrong_list_element.toml"]);
    assert_eq!(
        result.stdout,
        format!(
            "wrong_list_element.toml:2: doors.api.allowed_origins[1]: wrong type, expected string (ADM-2.9)\n{INVALID}"
        )
    );
}

#[test]
fn adm_2_9_entries_of_an_array_of_tables_follow_the_keys_shown() {
    let result = run(&["check", "--config", "issuers.toml"]);
    assert_eq!(
        result.stdout,
        format!(
            "issuers.toml:3: identity.issuers[0].audience: {UNKNOWN_IN_AN_ISSUER} (ADM-2.3)\n\
             issuers.toml:7: identity.issuers[1].max_scopes: wrong type, expected list (ADM-2.9)\n{INVALID}"
        )
    );
}

#[test]
fn adm_2_9_every_block_of_the_reference_follows_the_schema() {
    // The example blocks are checked against the schema only: some of their keys are required
    // elsewhere or `not yet available` in 0.2.0 (ADM-2.9).
    let schema_messages = [
        "not valid TOML",
        "unknown key",
        "wrong type",
        "secret reference",
        "defined in more than one file",
    ];
    let scratch = Scratch::new("reference-blocks");
    let blocks = reference_blocks();
    assert!(blocks.len() > 10);
    for (index, block) in blocks.iter().enumerate() {
        let path = scratch.write(&format!("block-{index}.toml"), block);
        let path = path.to_str().expect("the path is UTF-8");
        let result = run_in(scratch.path(), &["check", "--config", path]);
        for message in schema_messages {
            assert!(
                !result.stdout.contains(message),
                "block {index}: {}",
                result.stdout
            );
        }
    }
}

#[test]
fn adm_2_10_without_config_there_is_no_configuration_file() {
    let result = run(&["check"]);
    assert_eq!(
        result.stdout,
        format!("-: -: no configuration file (ADM-2.10)\n{INVALID}")
    );
    assert_eq!(result.status, 1);
}

#[test]
fn adm_2_10_same_key_in_two_files_is_reported_on_the_second() {
    let result = run(&["check", "--config", "first.toml", "--config", "second.toml"]);
    assert_eq!(
        result.stdout,
        format!(
            "second.toml:2: doors.sql.enabled: defined in more than one file (ADM-2.10)\n{INVALID}"
        )
    );
    assert_eq!(result.status, 1);
}

#[test]
fn adm_2_10_split_files_without_repeated_keys_are_valid() {
    let result = run(&["check", "--config", "valid.toml", "--config", "first.toml"]);
    assert_eq!(result.stdout, "ok\n");
    assert_eq!(result.status, 0);
}

// Covers: behavior/admin/configuration.md#17
#[test]
fn adm_2_12_a_door_of_a_later_version_is_not_yet_available_only_when_it_is_turned_on() {
    let scratch = Scratch::new("later-doors");
    let checked = |name: &str, text: &str| {
        let path = scratch.write(name, text);
        run(&[
            "check",
            "--config",
            "valid.toml",
            "--config",
            path.to_str().unwrap(),
        ])
    };
    let on = checked("on.toml", "[doors.sql]\nenabled = true\n");
    let line = format!("doors.sql.enabled: not yet available (ADM-2.12)\n{INVALID}");
    assert!(on.stdout.ends_with(&line), "{}", on.stdout);
    assert_eq!(on.stdout.lines().count(), 2, "{}", on.stdout);
    assert_eq!(on.status, 1);
    for enabled in ["enabled = false\n", ""] {
        let text = format!("[doors.sql]\n{enabled}listen = \"0.0.0.0:8445\"\n");
        let off = checked("off.toml", &text);
        assert_eq!((off.stdout.as_str(), off.status), ("ok\n", 0));
    }
}

#[test]
fn adm_2_12_the_keys_of_the_api_door_are_read_within_their_ranges() {
    let scratch = Scratch::new("api-keys");
    let given = [
        ("batch_max_requests", "50", "0"),
        ("batch_result_ttl_seconds", "300", "0"),
        ("buffer_before_first_byte", "\"8MB\"", "\"2GB\""),
        ("request_status_ttl_seconds", "900", "0"),
    ];
    let valid = std::fs::read_to_string(fixtures().join("valid.toml")).unwrap();
    let checked = |key: &str, value: &str| {
        let text = valid.replace("[doors.api]", &format!("[doors.api]\n{key} = {value}"));
        let path = scratch.write("keys.toml", &text);
        run(&["check", "--config", path.to_str().unwrap()])
    };
    for (key, allowed, outside) in given {
        let read = checked(key, allowed);
        assert_eq!((read.stdout.as_str(), read.status), ("ok\n", 0), "{key}");
        let refused = checked(key, outside);
        assert!(refused.stdout.contains(key), "{}", refused.stdout);
        assert_eq!(refused.status, 1, "{key}");
    }
}

#[test]
fn adm_2_10_unreadable_path_cannot_be_read() {
    let result = run(&["check", "--config", "missing.toml", "--config", "."]);
    assert_eq!(
        result.stdout,
        format!(
            "missing.toml: -: cannot be read (ADM-2.10)\n.: -: cannot be read (ADM-2.10)\n{INVALID}"
        )
    );
    assert_eq!(result.status, 1);
}

#[test]
fn adm_2_11_lines_are_ordered_by_file_then_by_key() {
    let result = run(&[
        "check",
        "--config",
        "several_problems.toml",
        "--config",
        "misspelled_key.toml",
    ]);
    assert_eq!(
        result.stdout,
        format!(
            "several_problems.toml:8: audit.sealed_key: secret reference required (ADM-2.2)\n\
             several_problems.toml:5: doors.api.listen: wrong type, expected string (ADM-2.9)\n\
             several_problems.toml:4: doors.api.zeta: {UNKNOWN_IN_THE_DOOR} (ADM-2.3)\n\
             several_problems.toml:1: environment: wrong type, expected string (ADM-2.9)\n\
             misspelled_key.toml:2: doors.api.enabeld: {UNKNOWN_IN_THE_DOOR} (ADM-2.3)\n{INVALID}"
        )
    );
    assert_eq!(result.stderr, "");
    assert_eq!(result.status, 1);
}

/// The report of `accipiter check` over `texts`, one file each, `first.toml` and `second.toml`,
/// which must not hold `never`, a value of them.
#[cfg(test)]
fn report_of(name: &str, texts: [&str; 2], never: &[&str]) -> String {
    let scratch = Scratch::new(name);
    let files = ["first.toml", "second.toml"];
    for (file, text) in files.iter().zip(texts) {
        scratch.write(file, text);
    }
    let arguments = ["check", "--config", files[0], "--config", files[1]];
    let result = run_in(scratch.path(), &arguments);
    assert_eq!((result.status, result.stderr.as_str()), (1, ""));
    for value in never {
        assert!(!result.stdout.contains(value), "{}", result.stdout);
    }
    result.stdout
}

// Covers: behavior/admin/configuration.md#18
#[test]
fn adm_2_11a_each_problem_says_its_line_and_what_to_write() {
    let first = "\n[identity]\nresource = \"r\"\n\n[limits.lanes.agents]\nworkers = \"many\"\n\n\
                 [limits.lanes.warn]\nworkers = 1\n\n[limits.lanes.external.nested]\ndeep = 1\n";
    // A path without a drive is not absolute on Windows.
    let key = if cfg!(windows) {
        "C:/invented"
    } else {
        "/invented"
    };
    let second = format!(
        "[audit]\nretention_day = 30\n\n[receipts]\n\
         signing_key = {{ file = \"{key}\", path = \"{key}\" }}\n\n\
         [cache.memory]\nenabled = true\n\n[limits.lanes.agents]\nworkers = 2\n"
    );
    let report = report_of("lines-schema", [first, &second], &["invented", "many"]);
    let expected = format!(
        "first.toml:6: limits.lanes.agents.workers: wrong type, expected integer (ADM-2.9)\n\
         first.toml:11: limits.lanes.external.nested: unknown key, expected one of: \
         concurrent_requests, daily_quota_seconds, max_result_bytes, max_rows, queue_length, \
         queue_wait_seconds, requests_per_minute, timeout_seconds, worker_memory, worker_temp, \
         worker_threads, workers (ADM-2.3)\n\
         first.toml:8: limits.lanes.warn: unknown key, expected one of: agents, background, external, screen, warm \
         (ADM-2.3)\n\
         second.toml:2: audit.retention_day: unknown key, expected one of: confirm_timeout_ms, \
         forward, group_commit_ms, group_max_records, retention_days, seal_interval_seconds, \
         seal_max_delay_seconds, seal_signing_key, seal_store, sealed_key, store, timestamps \
         (ADM-2.3)\n\
         second.toml:8: cache.memory.enabled: unknown key, expected one of: max_bytes (ADM-2.3)\n\
         second.toml:11: limits.lanes.agents.workers: defined in more than one file (ADM-2.10)\n\
         second.toml:5: receipts.signing_key.path: unknown key, expected one of: file (ADM-2.3)\n\
         {INVALID}"
    );
    assert_eq!(report, expected);
}

/// Once every key is known and has its type, the values and the absent keys are reported.
// Covers: behavior/admin/configuration.md#19
#[test]
fn adm_2_11a_a_value_of_a_closed_list_says_the_list_and_an_absent_key_has_no_line() {
    let first = "environment = \"invented\"\n[identity]\nresource = \"https://a.test.example\"\n\n\
                 [[identity.issuers]]\nid = \"company\"\nissuer = \"https://b.test.example\"\n\
                 max_scopes = []\n\n[[identity.issuers]]\nid = \"partners\"\nmax_scopes = []\n\
                 user_type = \"invented\"\nlane = \"warm\"\nsender_constraint = \"invented\"\n";
    let second = "[receipts]\nsigning_key = \"secret:r\"\n\n[doors.api]\nenabled = true\n\
                  listen = \"127.0.0.1:8443\"\n\n[doors.api.tls]\nmode = \"invented\"\n\n\
                  [[limits.overrides]]\nissuer = \"company\"\nlane = \"invented\"\n\
                  requests_per_minute = 0\n";
    let report = report_of("lines-values", [first, second], &["invented", "warm"]);
    let expected = format!(
        "first.toml: audit.seal_signing_key: required (ADM-2.9)\n\
         first.toml: audit.sealed_key: required (ADM-2.9)\n\
         first.toml:1: environment: value not allowed, expected one of: development, production, \
         test (ADM-2.3)\n\
         first.toml: identity.issuers[1].issuer: required (ADM-2.9)\n\
         first.toml:14: identity.issuers[1].lane: value not allowed, expected one of: agents, \
         external, screen (ADM-2.3)\n\
         first.toml:15: identity.issuers[1].sender_constraint: value not allowed, expected one \
         of: dpop, none (ADM-2.3)\n\
         first.toml:13: identity.issuers[1].user_type: value not allowed, expected one of: \
         external, internal, machine (ADM-2.3)\n\
         first.toml: secrets.directory: required (ADM-2.9)\n\
         first.toml: storage.durable.credentials: required (ADM-2.9)\n\
         first.toml: storage.durable.url: required (ADM-2.9)\n\
         first.toml: storage.local_temp.path: required (ADM-2.9)\n\
         first.toml: storage.owner_digest_key: required (ADM-2.9)\n\
         first.toml: storage.seals.credentials: required (ADM-2.9)\n\
         first.toml: storage.seals.url: required (ADM-2.9)\n\
         first.toml: storage.work.credentials: required (ADM-2.9)\n\
         first.toml: storage.work.url: required (ADM-2.9)\n\
         second.toml:9: doors.api.tls.mode: value not allowed, expected one of: direct, upstream \
         (ADM-2.3)\n\
         second.toml:13: limits.overrides[0].lane: value not allowed, expected one of: agents, \
         external, screen (ADM-2.3)\n\
         second.toml:14: limits.overrides[0].requests_per_minute: value not allowed (ADM-2.3)\n\
         {INVALID}"
    );
    assert_eq!(report, expected);
}

#[test]
fn adm_2_11a_what_is_not_toml_says_the_line_where_reading_stopped() {
    let broken = "[audit]\nretention_days = 30\nsealed_key = \"invented\n";
    let report = report_of(
        "lines-toml",
        ["\n\nenvironment = = 1\n", broken],
        &["invented"],
    );
    assert_eq!(
        report,
        format!(
            "first.toml:3: -: not valid TOML (ADM-2.3)\n\
             second.toml:3: -: not valid TOML (ADM-2.3)\n{INVALID}"
        )
    );
}

#[test]
fn adm_2_11_secret_value_of_an_invalid_file_never_appears() {
    for file in ["several_problems.toml", "plain_secret.toml"] {
        let result = run(&["check", "--config", file]);
        assert!(result.stdout.ends_with(INVALID));
        assert!(!result.stdout.contains("plain-"), "{}", result.stdout);
        assert!(!result.stderr.contains("plain-"));
    }
}

#[test]
fn adm_2_4_valid_configuration_prints_ok() {
    let result = run(&["check", "--config", "valid.toml"]);
    assert_eq!(result.stdout, "ok\n");
    assert_eq!(result.stderr, "");
    assert_eq!(result.status, 0);
}

#[test]
fn adm_2_4_check_writes_no_file() {
    let scratch = Scratch::new("writes-no-file");
    let valid = fixtures().join("valid.toml");
    let invalid = fixtures().join("several_problems.toml");
    for file in [valid, invalid] {
        let file = file.to_str().expect("the path is UTF-8");
        run_in(scratch.path(), &["check", "--config", file]);
    }
    assert_eq!(scratch.entries(), Vec::<String>::new());
}

#[test]
fn adm_1_5_check_needs_no_token_and_opens_no_network_connection() {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("a local port is bound");
    listener
        .set_nonblocking(true)
        .expect("the listener is non-blocking");
    let address = format!(
        "http://{}",
        listener.local_addr().expect("the port is known")
    );
    let scratch = Scratch::new("no-network");
    let config = format!(
        "{BUSINESS_TIME_ZONE}environment = \"development\"\n[telemetry]\n\
         otlp_endpoint = \"{address}\"\n\n\
         [identity]\nresource = \"https://accipiter.example\"\ndev_issuer = true\n\n\
         [[identity.issuers]]\nid = \"local\"\nissuer = \"{address}\"\nuser_type = \"internal\"\n\
         lane = \"screen\"\nadvertise = false\nmax_scopes = []\n\
         {GENERAL_LIMITS}{MERGUS_CATALOG}{SECRETS_DIRECTORY}{STARTUP_TABLES}"
    );
    let path = scratch.write("network.toml", &config);
    let path = path.to_str().expect("the path is UTF-8");
    let proxy = [
        ("HTTPS_PROXY", address.as_str()),
        ("HTTP_PROXY", address.as_str()),
    ];
    let result = run_with(scratch.path(), &["check", "--config", path], &proxy);
    assert_eq!(result.stdout, "ok\n");
    let accepted = listener.accept();
    assert!(
        matches!(&accepted, Err(error) if error.kind() == std::io::ErrorKind::WouldBlock),
        "check opened a connection"
    );
}

#[test]
fn adm_1_6_the_binary_has_no_screen_only_the_command_line() {
    let result = run(&["check", "--config", "valid.toml"]);
    assert_eq!(result.status, 0);
    assert!(
        result
            .stdout
            .chars()
            .all(|character| character == '\n' || !character.is_control())
    );
    assert_eq!(result.stderr, "");
}

#[test]
fn adm_2_1_configuration_comes_only_from_the_files_given() {
    let directory = fixtures();
    let invalid = fixtures().join("several_problems.toml");
    let invalid = invalid.to_str().expect("the path is UTF-8");
    let environment = [
        ("ACCIPITER_CONFIG", invalid),
        ("ACCIPITER_CONFIGURATION", invalid),
        ("ACCIPITER_ENVIRONMENT", "development"),
        ("ACCIPITER_DOORS_API_LISTEN", "1"),
    ];
    for arguments in [&["check"][..], &["check", "--config", "valid.toml"][..]] {
        let plain = run_with(&directory, arguments, &[]);
        let influenced = run_with(&directory, arguments, &environment);
        assert_eq!(plain.stdout, influenced.stdout);
        assert_eq!(plain.status, influenced.status);
    }
}

#[test]
fn adm_2_9_tables_whose_keys_the_deployment_names_accept_any_name() {
    let result = run(&["check", "--config", "named_keys_valid.toml"]);
    assert_eq!(result.stdout, "ok\n");
    assert_eq!(result.status, 0);
}

#[test]
fn adm_2_9_entries_of_tables_whose_keys_the_deployment_names_are_checked() {
    let result = run(&["check", "--config", "named_keys_invalid.toml"]);
    assert_eq!(
        result.stdout,
        format!(
            "named_keys_invalid.toml:19: audit.store.url: unknown key (ADM-2.3)\n\
             named_keys_invalid.toml:12: executors.duckdb.sources.bronze.credentials: secret reference required (ADM-2.2)\n\
             named_keys_invalid.toml:13: executors.duckdb.sources.bronze.location: unknown key, expected one of: credentials, max_concurrent_queries (ADM-2.3)\n\
             named_keys_invalid.toml:9: identity.issuers[0].attributes.region: secret reference not allowed (ADM-2.2)\n\
             named_keys_invalid.toml:6: identity.issuers[0].roles_map.other: wrong type, expected string (ADM-2.9)\n\
             named_keys_invalid.toml:15: limits.lanes.other: unknown key, expected one of: agents, background, external, screen, warm (ADM-2.3)\n{INVALID}"
        )
    );
    assert!(!result.stdout.contains("plain-"));
    assert_eq!(result.status, 1);
}

#[test]
fn adm_2_10_a_source_defined_in_two_files_is_reported() {
    let result = run(&[
        "check",
        "--config",
        "named_keys_valid.toml",
        "--config",
        "named_keys_repeated.toml",
    ]);
    assert_eq!(
        result.stdout,
        format!(
            "named_keys_repeated.toml:2: executors.duckdb.sources.silver.credentials: defined in more than one file (ADM-2.10)\n{INVALID}"
        )
    );
}

#[test]
fn adm_10_12_lim_1_1_the_general_limits_have_defaults() {
    let scratch = Scratch::new("no-general-limits");
    let valid = std::fs::read_to_string(fixtures().join("valid.toml")).expect("the fixture reads");
    let (without_any, _) = valid
        .split_once("[limits.defaults]")
        .expect("the fixture has general limits");
    let without_one = valid.replace("timeout_seconds = 30\n", "");
    for text in [without_any, &without_one] {
        let path = scratch.write("accipiter.toml", text);
        let path = path.to_str().expect("the path is UTF-8");
        let result = run_in(scratch.path(), &["check", "--config", path]);
        assert_eq!((result.stdout.as_str(), result.status), ("ok\n", 0));
    }
}

#[test]
fn idn_1_4_no_configuration_key_holds_a_password_in_clear() {
    let reference = include_str!("../../../spec/reference/configuration.md");
    let (mut keys, mut in_block) = (0, false);
    for line in reference.lines().map(str::trim) {
        if line.starts_with("```") {
            in_block = line == "```toml";
            continue;
        }
        let Some((key, value)) = line.split_once('=').filter(|_| in_block) else {
            continue;
        };
        let key = key.trim().to_lowercase();
        if ["password", "secret", "credential"]
            .iter()
            .any(|word| key.contains(word))
        {
            keys += 1;
            let value = value.split('#').next().unwrap_or_default().trim();
            assert!(value.starts_with("\"secret:"), "{key} = {value}");
        }
    }
    assert!(keys > 0);
}
