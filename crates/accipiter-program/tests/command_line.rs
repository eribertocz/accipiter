//! Integration tests of the command line: usage errors (ADM-2.12, ADM-2.13). `serve` and
//! `identity explain` arrive in 0.2.0, `admin` and `check --connect` in 0.3.0, `audit verify` in
//! 0.5.0 and `receipt verify` in 0.6.0: every command is available.

#[cfg(test)]
mod common;

use common::{messages_of, run};

const COMMANDS: &str = "commands: serve, check, identity explain, audit verify, receipt verify, admin, probe, \
     backup verify, --version\n";

#[test]
fn aud_8_4a_audit_verify_without_its_options_is_a_usage_error_without_repeating_them() {
    for arguments in [
        &["audit", "verify"][..],
        &[
            "audit",
            "verify",
            "--config",
            "a.toml",
            "--keys",
            "secret-keys.json",
        ],
        &[
            "audit",
            "verify",
            "--config",
            "a.toml",
            "--keys",
            "missing-keys.json",
            "--from",
            "2026-11-28T00:00:00Z",
            "--to",
            "2026-11-29T00:00:00Z",
        ],
    ] {
        let result = run(arguments);
        assert_eq!(
            result.stdout,
            format!("ACC_ADM_USAGE_INVALID: audit verify\n{COMMANDS}"),
            "{arguments:?}"
        );
        assert!(!result.stdout.contains("keys.json"));
        assert_eq!(result.status, 2);
    }
}

#[test]
fn adm_2_12_receipt_verify_is_available_in_0_6_0() {
    let result = run(&["receipt", "verify"]);
    assert_eq!(
        result.stdout,
        format!("ACC_ADM_USAGE_INVALID: receipt verify\n{COMMANDS}")
    );
    assert_eq!(result.status, 2);
    assert!(!result.stdout.contains("ACC_NOT_YET_AVAILABLE"));
}

#[test]
fn rcp_6_3a_receipt_verify_usage_never_repeats_an_argument() {
    for arguments in [
        &["receipt", "verify", "--receipt", "secret-receipt.jws"][..],
        &[
            "receipt",
            "verify",
            "--receipt",
            "r.jws",
            "--keys",
            "k.json",
            "--token",
            "secret-token",
        ],
    ] {
        let result = run(arguments);
        assert_eq!(
            result.stdout,
            format!("ACC_ADM_USAGE_INVALID: receipt verify\n{COMMANDS}"),
            "{arguments:?}"
        );
        assert!(!result.stdout.contains("secret"));
        assert_eq!(result.status, 2);
    }
}

#[test]
fn adm_2_4a_check_connect_first_validates_the_configuration() {
    let result = run(&["check", "--connect"]);
    assert_eq!(
        result.stdout,
        "-: -: no configuration file (ADM-2.10)\nACC_ADM_CONFIG_INVALID\n"
    );
    assert_eq!(result.status, 1);
    assert!(!result.stdout.contains("ACC_NOT_YET_AVAILABLE"));
}

#[test]
fn adm_1_4_admin_usage_follows_adm_2_13_and_never_repeats_an_argument() {
    for arguments in [
        &["admin"][..],
        &["admin", "--token", "invented-secret", "models", "list"],
        &[
            "admin",
            "--server",
            "http://a.test.example",
            "--token-file",
            "t",
            "models",
            "list",
        ],
    ] {
        let result = run(arguments);
        assert_eq!(
            result.stdout,
            format!("ACC_ADM_USAGE_INVALID: admin\n{COMMANDS}"),
            "{arguments:?}"
        );
        assert!(!result.stdout.contains("invented-secret"));
        assert_eq!(result.status, 2);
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
        messages_of(&serve.stdout),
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

#[test]
fn idn_1_4_no_command_manages_users_or_passwords_or_answers_with_a_token() {
    for word in ["user", "users", "password", "token"] {
        assert!(!COMMANDS.contains(word), "{word}");
        for arguments in [&[word][..], &[word, "create"], &["admin", word, "create"]] {
            let result = run(arguments);
            assert_eq!(result.status, 2, "{arguments:?}");
            assert!(
                result.stdout.starts_with("ACC_ADM_USAGE_INVALID: "),
                "{arguments:?}: {}",
                result.stdout
            );
        }
    }
}
