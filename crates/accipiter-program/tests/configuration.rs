//! Integration tests of `accipiter check` (ADM-2.1 to ADM-2.11, ADM-1.5, ADM-1.6).

#[cfg(test)]
mod common;

use common::{
    BUSINESS_TIME_ZONE, GENERAL_LIMITS, MERGUS_CATALOG, SECRETS_DIRECTORY, STARTUP_TABLES, Scratch,
    fixtures, reference_blocks, run, run_in, run_with,
};

const INVALID: &str = "ACC_ADM_CONFIG_INVALID\n";

#[test]
fn adm_2_3_misspelled_key_is_unknown_and_names_file_and_key() {
    let result = run(&["check", "--config", "misspelled_key.toml"]);
    assert_eq!(
        result.stdout,
        format!("misspelled_key.toml: doors.api.enabeld: unknown key (ADM-2.3)\n{INVALID}")
    );
    assert_eq!(result.status, 1);
}

#[test]
fn adm_2_3_file_that_is_not_toml_is_reported() {
    let result = run(&["check", "--config", "not_toml.toml"]);
    assert_eq!(
        result.stdout,
        format!("not_toml.toml: -: not valid TOML (ADM-2.3)\n{INVALID}")
    );
    assert_eq!(result.status, 1);
}

#[test]
fn adm_2_2_plain_value_where_reference_shows_secret_is_invalid() {
    let result = run(&["check", "--config", "plain_secret.toml"]);
    assert_eq!(
        result.stdout,
        format!(
            "plain_secret.toml: sessions.signing_key: secret reference required (ADM-2.2)\n{INVALID}"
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
            "secret_not_allowed.toml: doors.api.listen: secret reference not allowed (ADM-2.2)\n{INVALID}"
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
            "number_for_string.toml: doors.api.listen: wrong type, expected string (ADM-2.9)\n{INVALID}"
        )
    );
}

#[test]
fn adm_2_9_list_element_of_wrong_type_is_reported_with_its_index() {
    let result = run(&["check", "--config", "wrong_list_element.toml"]);
    assert_eq!(
        result.stdout,
        format!(
            "wrong_list_element.toml: doors.api.allowed_origins[1]: wrong type, expected string (ADM-2.9)\n{INVALID}"
        )
    );
}

#[test]
fn adm_2_9_entries_of_an_array_of_tables_follow_the_keys_shown() {
    let result = run(&["check", "--config", "issuers.toml"]);
    assert_eq!(
        result.stdout,
        format!(
            "issuers.toml: identity.issuers[0].audience: unknown key (ADM-2.3)\n\
             issuers.toml: identity.issuers[1].max_scopes: wrong type, expected list (ADM-2.9)\n{INVALID}"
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
            "second.toml: doors.sql.enabled: defined in more than one file (ADM-2.10)\n{INVALID}"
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

// Covers: behavior/administration/configuration.md#17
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
    for door in ["mcp", "sql"] {
        let on = checked("on.toml", &format!("[doors.{door}]\nenabled = true\n"));
        let line = format!("doors.{door}.enabled: not yet available (ADM-2.12)\n{INVALID}");
        assert!(on.stdout.ends_with(&line), "{}", on.stdout);
        assert_eq!(on.stdout.lines().count(), 2, "{}", on.stdout);
        assert_eq!(on.status, 1);
        for enabled in ["enabled = false\n", ""] {
            let text = format!("[doors.{door}]\n{enabled}listen = \"0.0.0.0:8445\"\n");
            let off = checked("off.toml", &text);
            assert_eq!((off.stdout.as_str(), off.status), ("ok\n", 0));
        }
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
            "several_problems.toml: audit.sealed_key: secret reference required (ADM-2.2)\n\
             several_problems.toml: doors.api.listen: wrong type, expected string (ADM-2.9)\n\
             several_problems.toml: doors.api.zeta: unknown key (ADM-2.3)\n\
             several_problems.toml: environment: wrong type, expected string (ADM-2.9)\n\
             misspelled_key.toml: doors.api.enabeld: unknown key (ADM-2.3)\n{INVALID}"
        )
    );
    assert_eq!(result.stderr, "");
    assert_eq!(result.status, 1);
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
            "named_keys_invalid.toml: audit.store.url: unknown key (ADM-2.3)\n\
             named_keys_invalid.toml: executors.duckdb.sources.bronze.credentials: secret reference required (ADM-2.2)\n\
             named_keys_invalid.toml: executors.duckdb.sources.bronze.location: unknown key (ADM-2.3)\n\
             named_keys_invalid.toml: identity.issuers[0].attributes.region: secret reference not allowed (ADM-2.2)\n\
             named_keys_invalid.toml: identity.issuers[0].roles_map.other: wrong type, expected string (ADM-2.9)\n\
             named_keys_invalid.toml: limits.lanes.other: unknown key (ADM-2.3)\n{INVALID}"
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
            "named_keys_repeated.toml: executors.duckdb.sources.silver.credentials: defined in more than one file (ADM-2.10)\n{INVALID}"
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
