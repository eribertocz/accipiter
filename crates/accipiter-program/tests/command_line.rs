//! Integration tests of the command line: commands not yet available and usage errors
//! (ADM-2.12, ADM-2.13, RDM-4.1). `serve` and `identity explain` arrive in 0.2.0 and are
//! available.

#[cfg(test)]
mod common;

use common::run;

const COMMANDS: &str =
    "commands: serve, check, identity explain, audit verify, receipt verify, admin\n";

const NOT_YET_AVAILABLE: [(&[&str], &str); 4] = [
    (
        &["check", "--connect"],
        "ACC_NOT_YET_AVAILABLE: check --connect arrives in 0.3.0\n",
    ),
    (
        &["admin"],
        "ACC_NOT_YET_AVAILABLE: admin arrives in 0.3.0\n",
    ),
    (
        &["audit", "verify"],
        "ACC_NOT_YET_AVAILABLE: audit verify arrives in 0.5.0\n",
    ),
    (
        &["receipt", "verify"],
        "ACC_NOT_YET_AVAILABLE: receipt verify arrives in 0.6.0\n",
    ),
];

#[test]
fn adm_2_12_each_command_not_yet_available_names_its_version() {
    for (arguments, expected) in NOT_YET_AVAILABLE {
        let result = run(arguments);
        assert_eq!(result.stdout, expected, "{arguments:?}");
        assert_eq!(result.status, 1, "{arguments:?}");
    }
}

#[test]
fn adm_2_12_check_connect_with_a_configuration_is_not_yet_available() {
    let result = run(&["check", "--config", "valid.toml", "--connect"]);
    assert_eq!(
        result.stdout,
        "ACC_NOT_YET_AVAILABLE: check --connect arrives in 0.3.0\n"
    );
    assert_eq!(result.status, 1);
}

#[test]
fn rdm_4_1_a_command_of_a_later_version_exits_with_status_1() {
    for (arguments, _) in NOT_YET_AVAILABLE {
        let result = run(arguments);
        assert!(
            result.stdout.starts_with("ACC_NOT_YET_AVAILABLE: "),
            "{arguments:?}"
        );
        assert_eq!(result.status, 1, "{arguments:?}");
    }
}

#[test]
fn adm_2_13_unknown_command_is_a_usage_error_without_repeating_it() {
    let result = run(&["chek"]);
    assert_eq!(
        result.stdout,
        format!("ACC_ADM_USAGE_INVALID: accipiter\n{COMMANDS}")
    );
    assert!(!result.stdout.contains("chek"));
    assert!(!result.stderr.contains("chek"));
    assert_eq!(result.status, 2);
}

#[test]
fn adm_2_13_missing_command_is_a_usage_error() {
    let result = run(&[]);
    assert_eq!(
        result.stdout,
        format!("ACC_ADM_USAGE_INVALID: accipiter\n{COMMANDS}")
    );
    assert_eq!(result.status, 2);
}

#[test]
fn adm_2_13_unknown_option_names_the_command_being_read() {
    let result = run(&["check", "--confg", "valid.toml"]);
    assert_eq!(
        result.stdout,
        format!("ACC_ADM_USAGE_INVALID: check\n{COMMANDS}")
    );
    assert!(!result.stdout.contains("confg"));
    assert_eq!(result.status, 2);
}

#[test]
fn adm_2_13_missing_argument_is_a_usage_error() {
    let cases: [(&[&str], &str); 4] = [
        (&["check", "--config"], "check"),
        (&["identity"], "identity"),
        (&["audit", "check"], "audit"),
        (&["receipt"], "receipt"),
    ];
    for (arguments, command) in cases {
        let result = run(arguments);
        assert_eq!(
            result.stdout,
            format!("ACC_ADM_USAGE_INVALID: {command}\n{COMMANDS}"),
            "{arguments:?}"
        );
        assert_eq!(result.status, 2, "{arguments:?}");
    }
}

#[test]
fn adm_2_13_unexpected_argument_of_check_is_a_usage_error() {
    let result = run(&["check", "valid.toml"]);
    assert_eq!(
        result.stdout,
        format!("ACC_ADM_USAGE_INVALID: check\n{COMMANDS}")
    );
    assert_eq!(result.status, 2);
}

#[test]
fn adm_2_12_serve_and_identity_explain_are_available_in_0_2_0() {
    let serve = run(&["serve"]);
    assert_eq!(
        serve.stdout,
        "-: -: no configuration file (ADM-2.10)\nACC_ADM_CONFIG_INVALID\n"
    );
    assert_eq!(serve.status, 1);
    let explain = run(&["identity", "explain"]);
    assert_eq!(
        explain.stdout,
        format!("ACC_ADM_USAGE_INVALID: identity explain\n{COMMANDS}")
    );
    assert_eq!(explain.status, 2);
}
