use std::num::NonZeroU64;

use accipiter_audit::{GroupCommit, SealSettings};
use accipiter_storage::places::{ExpectedReplicas, Transport};

use accipiter_storage::places::{BucketName, PlaceLocation};

use super::*;
use crate::configuration::GENERAL_LIMITS;

fn findings(text: &str) -> Vec<Found> {
    let mut found = Vec::new();
    form_findings(&text.parse().unwrap(), &mut found);
    found
}

fn endpoint() -> S3Endpoint {
    S3Endpoint::new(
        "https://s3.company.example",
        "us-east-1",
        true,
        Transport::HttpsOnly,
    )
    .unwrap()
}

#[test]
fn ops_1_1_the_keys_of_the_start_up_are_required_in_0_3_0() {
    let mut found = findings("");
    found.sort_by(|left, right| left.0.cmp(&right.0));
    let mut expected: Vec<Found> = [
        "audit.retention_days",
        "audit.sealed_key",
        "audit.seal_signing_key",
        "business_time_zone",
        "receipts.signing_key",
        "storage.durable.credentials",
        "storage.durable.max_bytes",
        "storage.durable.url",
        "storage.local_temp.max_bytes",
        "storage.local_temp.path",
        "storage.seals.credentials",
        "storage.seals.max_bytes",
        "storage.seals.url",
        "storage.work.credentials",
        "storage.work.max_bytes",
        "storage.work.url",
    ]
    .iter()
    .map(|key| ((*key).to_owned(), Problem::Required))
    .collect();
    expected.sort_by(|left, right| left.0.cmp(&right.0));
    assert_eq!(found, expected);
    assert_eq!(findings(&format!("{BUSINESS_TIME_ZONE}{STARTUP_KEYS}")), []);
}

#[test]
fn rcp_2_8_the_retention_of_the_audit_log_is_required_and_at_least_one_day() {
    let keys = format!("{BUSINESS_TIME_ZONE}{STARTUP_KEYS}");
    let without = keys.replace("retention_days = 1825\n", "");
    assert_eq!(
        findings(&without),
        [("audit.retention_days".to_owned(), Problem::Required)]
    );
    for value in ["0", "-1", "\"1825\"", "4294967296"] {
        let text = keys.replace(
            "retention_days = 1825",
            &format!("retention_days = {value}"),
        );
        assert_eq!(
            findings(&text),
            [("audit.retention_days".to_owned(), Problem::ValueNotAllowed)],
            "{value}"
        );
    }
    let complete = format!("{keys}\n{GENERAL_LIMITS}");
    let settings = startup(&complete.parse().unwrap(), Some(&endpoint())).unwrap();
    assert_eq!(settings.audit_retention_days.get(), 1825);
}

#[test]
fn aud_5_2a_the_master_key_of_the_audit_log_is_a_required_secret() {
    let keys = format!("{BUSINESS_TIME_ZONE}{STARTUP_KEYS}");
    let without = keys.replace("sealed_key = \"secret:accipiter_audit_master_key\"\n", "");
    assert_eq!(
        findings(&without),
        [("audit.sealed_key".to_owned(), Problem::Required)]
    );
    let complete = format!("{keys}\n{GENERAL_LIMITS}");
    let settings = startup(&complete.parse().unwrap(), Some(&endpoint())).unwrap();
    assert_eq!(
        settings.audit_sealed_key.as_str(),
        "accipiter_audit_master_key"
    );
}

#[test]
fn ops_2_1_a_place_is_an_s3_bucket_with_a_secret_and_a_cap() {
    let text = format!("{BUSINESS_TIME_ZONE}{STARTUP_KEYS}")
        .replace("s3://accipiter-work", "var/lib/work")
        .replace("secret:storage_seals", "secret:")
        .replace("\"20GB\"", "\"0GB\"");
    let mut found = findings(&text);
    found.sort_by(|left, right| left.0.cmp(&right.0));
    assert_eq!(
        found,
        [
            (
                "storage.seals.credentials".to_owned(),
                Problem::ValueNotAllowed
            ),
            (
                "storage.seals.max_bytes".to_owned(),
                Problem::ValueNotAllowed
            ),
            ("storage.work.url".to_owned(), Problem::ValueNotAllowed),
        ]
    );
}

#[test]
fn ops_1_1_the_start_up_settings_are_built_from_the_reference_keys() {
    let text = format!(
        "{BUSINESS_TIME_ZONE}{STARTUP_KEYS}\n{GENERAL_LIMITS}\n[executors.duckdb.sources.gold]\n\
         credentials = \"secret:gold_readonly\"\n[models]\nrequire_second_approver = true\n"
    );
    let settings = startup(&text.parse().unwrap(), Some(&endpoint())).unwrap();
    assert_eq!(settings.business_time_zone, "America/La_Paz");
    assert_eq!(settings.receipt_key.as_str(), "accipiter_receipt_key");
    assert_eq!(settings.sources, BTreeSet::from(["gold".to_owned()]));
    assert!(settings.require_second_approver);
    assert_eq!(settings.workers.get(), 4);
    assert_eq!(settings.worker_threads.get(), 4);
    assert_eq!(settings.storage.s3, Some(endpoint()));
    assert_eq!(
        settings.storage.durable.location,
        PlaceLocation::S3 {
            bucket: BucketName::new("accipiter-durable").unwrap(),
            credentials: SecretReference::named("storage_durable").unwrap(),
        }
    );
    assert_eq!(settings.storage.seals.max_bytes.bytes(), 20 << 30);
    assert_eq!(
        settings.storage.local_temporary.path,
        PathBuf::from("/var/lib/accipiter/tmp")
    );
}

#[test]
fn exd_4_1_without_sources_and_without_models_the_defaults_hold() {
    let text = format!("{BUSINESS_TIME_ZONE}{STARTUP_KEYS}\n{GENERAL_LIMITS}");
    let settings = startup(&text.parse().unwrap(), Some(&endpoint())).unwrap();
    assert!(settings.sources.is_empty());
    assert!(!settings.require_second_approver);
}

#[test]
fn aud_6_3_aud_6_6_the_keys_of_group_commit_have_defaults_and_ranges() {
    let keys = format!("{BUSINESS_TIME_ZONE}{STARTUP_KEYS}");
    let complete = format!("{keys}\n{GENERAL_LIMITS}");
    let settings = startup(&complete.parse().unwrap(), Some(&endpoint())).unwrap();
    assert_eq!(settings.audit_group_commit, GroupCommit::default());
    let set = |lines: &str| {
        keys.replace(
            "retention_days = 1825",
            &format!("retention_days = 1825\n{lines}"),
        )
    };
    let chosen = format!(
        "{}\n{GENERAL_LIMITS}",
        set("group_commit_ms = 0\ngroup_max_records = 4096\nconfirm_timeout_ms = 100")
    );
    let settings = startup(&chosen.parse().unwrap(), Some(&endpoint())).unwrap();
    assert_eq!(
        settings.audit_group_commit,
        GroupCommit::new(0, 4096, 100).unwrap()
    );
    for (line, key) in [
        ("group_commit_ms = 101", "audit.group_commit_ms"),
        ("group_commit_ms = -1", "audit.group_commit_ms"),
        ("group_max_records = 0", "audit.group_max_records"),
        ("group_max_records = 4097", "audit.group_max_records"),
        ("confirm_timeout_ms = 99", "audit.confirm_timeout_ms"),
        ("confirm_timeout_ms = 30001", "audit.confirm_timeout_ms"),
    ] {
        assert_eq!(
            findings(&set(line)),
            [(key.to_owned(), Problem::ValueNotAllowed)],
            "{line}"
        );
    }
}

/// A `file:///<absolute path>` URL on this platform.
fn file_url(path: &str) -> String {
    if cfg!(windows) {
        format!("file:///C:{path}")
    } else {
        format!("file://{path}")
    }
}

#[test]
fn ops_2_8_a_local_place_is_a_file_url_without_credentials() {
    let text = format!("{BUSINESS_TIME_ZONE}{STARTUP_KEYS}")
        .replace(
            "url = \"s3://accipiter-durable\"\ncredentials = \"secret:storage_durable\"\n",
            &format!("url = \"{}\"\n", file_url("/data/durable")),
        )
        .replace(
            "url = \"s3://accipiter-seals\"\ncredentials = \"secret:storage_seals\"\n",
            &format!("url = \"{}\"\n", file_url("/data/seals")),
        );
    assert_eq!(findings(&text), []);
    let complete = format!("{text}\n{GENERAL_LIMITS}\n[deployment]\nexpected_replicas = 1\n");
    let settings = startup(&complete.parse().unwrap(), Some(&endpoint())).unwrap();
    let expected = |path: &str| PlaceLocation::Local {
        path: PathBuf::from(if cfg!(windows) {
            format!("C:{path}")
        } else {
            path.to_owned()
        }),
    };
    assert_eq!(settings.storage.durable.location, expected("/data/durable"));
    assert_eq!(settings.storage.seals.location, expected("/data/seals"));
    assert!(matches!(
        settings.storage.work.location,
        PlaceLocation::S3 { .. }
    ));
    assert_eq!(settings.expected_replicas, ExpectedReplicas::One);
}

#[test]
fn adm_10_8_the_three_places_take_an_absolute_path_as_its_file_address() {
    let root = if cfg!(windows) { "C:/data" } else { "/data" };
    let address = if cfg!(windows) {
        "file:///C:/data"
    } else {
        "file:///data"
    };
    for place in ["durable", "seals", "work"] {
        let section = |url: &str| -> Table {
            format!("url = \"{url}/{place}\"\nmax_bytes = \"1GB\"\n")
                .parse()
                .unwrap()
        };
        let path = section(root);
        let mut found = Vec::new();
        place_findings(place, Some(&path), &mut found);
        assert_eq!(found, Vec::new());
        let declared = place_declaration(place, &path);
        assert!(declared.is_some());
        assert_eq!(declared, place_declaration(place, &section(address)));
        let mut with_credentials = path;
        with_credentials.insert("credentials".to_owned(), Value::from("secret:s"));
        place_findings(place, Some(&with_credentials), &mut found);
        let key = format!("storage.{place}.credentials");
        assert_eq!(found, [(key, Problem::ValueNotAllowed)]);
    }
    let copy: Table = format!("url = \"{root}/copy\"\nmax_bytes = \"1GB\"\n")
        .parse()
        .unwrap();
    assert_eq!(place_declaration("seals_copy", &copy), None);
}

#[test]
fn ops_2_8_a_relative_path_or_credentials_on_a_local_place_are_not_allowed() {
    let keys = format!("{BUSINESS_TIME_ZONE}{STARTUP_KEYS}");
    let relative = keys.replace(
        "url = \"s3://accipiter-durable\"\ncredentials = \"secret:storage_durable\"\n",
        "url = \"file://data/durable\"\n",
    );
    assert_eq!(
        findings(&relative),
        [("storage.durable.url".to_owned(), Problem::ValueNotAllowed)]
    );
    let with_credentials = keys.replace(
        "url = \"s3://accipiter-durable\"",
        &format!("url = \"{}\"", file_url("/data/durable")),
    );
    assert_eq!(
        findings(&with_credentials),
        [(
            "storage.durable.credentials".to_owned(),
            Problem::ValueNotAllowed
        )]
    );
}

#[test]
fn ops_2_9_only_one_expected_replica_is_one() {
    let keys = format!("{BUSINESS_TIME_ZONE}{STARTUP_KEYS}\n{GENERAL_LIMITS}");
    for (deployment, expected) in [
        ("", ExpectedReplicas::NotOne),
        (
            "[deployment]\nexpected_replicas = 1\n",
            ExpectedReplicas::One,
        ),
        (
            "[deployment]\nexpected_replicas = 2\n",
            ExpectedReplicas::NotOne,
        ),
        (
            "[deployment]\nexpected_replicas = 0\n",
            ExpectedReplicas::NotOne,
        ),
    ] {
        let text = format!("{keys}\n{deployment}");
        let settings = startup(&text.parse().unwrap(), Some(&endpoint())).unwrap();
        assert_eq!(settings.expected_replicas, expected, "{deployment}");
    }
}

#[test]
fn aud_7_2_the_seal_signing_key_is_a_required_secret() {
    let keys = format!("{BUSINESS_TIME_ZONE}{STARTUP_KEYS}");
    let line = "seal_signing_key = \"secret:accipiter_audit_seal_key\"\n";
    assert_eq!(
        findings(&keys.replace(line, "")),
        [("audit.seal_signing_key".to_owned(), Problem::Required)]
    );
    for value in ["\"accipiter_audit_seal_key\"", "\"secret:\"", "7"] {
        let text = keys.replace(line, &format!("seal_signing_key = {value}\n"));
        assert_eq!(
            findings(&text),
            [(
                "audit.seal_signing_key".to_owned(),
                Problem::ValueNotAllowed
            )],
            "{value}"
        );
    }
    let complete = format!("{keys}\n{GENERAL_LIMITS}");
    let settings = startup(&complete.parse().unwrap(), Some(&endpoint())).unwrap();
    assert_eq!(settings.seal_key.as_str(), "accipiter_audit_seal_key");
}

#[test]
fn aud_7_1_aud_7_4_the_seal_interval_and_delay_have_defaults() {
    let keys = format!("{BUSINESS_TIME_ZONE}{STARTUP_KEYS}");
    let complete = format!("{keys}\n{GENERAL_LIMITS}");
    let settings = startup(&complete.parse().unwrap(), Some(&endpoint())).unwrap();
    assert_eq!(settings.audit_seals, SealSettings::default());
    let set = |lines: &str| {
        keys.replace(
            "retention_days = 1825",
            &format!("retention_days = 1825\n{lines}"),
        )
    };
    let chosen = format!(
        "{}\n{GENERAL_LIMITS}",
        set("seal_interval_seconds = 30\nseal_max_delay_seconds = 600")
    );
    let settings = startup(&chosen.parse().unwrap(), Some(&endpoint())).unwrap();
    assert_eq!(
        settings.audit_seals,
        SealSettings::new(NonZeroU64::new(30).unwrap(), NonZeroU64::new(600).unwrap())
    );
    for (line, key) in [
        ("seal_interval_seconds = 0", "audit.seal_interval_seconds"),
        (
            "seal_interval_seconds = \"60\"",
            "audit.seal_interval_seconds",
        ),
        (
            "seal_max_delay_seconds = -1",
            "audit.seal_max_delay_seconds",
        ),
    ] {
        assert_eq!(
            findings(&set(line)),
            [(key.to_owned(), Problem::ValueNotAllowed)],
            "{line}"
        );
    }
}

#[test]
fn ops_2_2_the_expiry_credential_is_optional() {
    let text = format!("{BUSINESS_TIME_ZONE}{STARTUP_KEYS}\n{GENERAL_LIMITS}");
    let settings = startup(&text.parse().unwrap(), Some(&endpoint())).unwrap();
    assert_eq!(settings.storage.durable_expiry, None);
    let with_expiry = format!(
        "{BUSINESS_TIME_ZONE}{STARTUP_KEYS}\n{GENERAL_LIMITS}\n[storage.durable_expiry]\n\
         credentials = \"secret:storage_durable_expiry\"\n"
    );
    let settings = startup(&with_expiry.parse().unwrap(), Some(&endpoint())).unwrap();
    assert_eq!(
        settings.storage.durable_expiry,
        Some(SecretReference::named("storage_durable_expiry").unwrap())
    );
}

#[test]
fn aud_9_1_the_retention_stays_required() {
    let text = format!("{BUSINESS_TIME_ZONE}{STARTUP_KEYS}\n{GENERAL_LIMITS}")
        .replace("\nretention_days = 1825\n", "\n");
    assert_eq!(startup(&text.parse().unwrap(), Some(&endpoint())), None);
}
