use accipiter_contracts::Timestamp;
use accipiter_ports::{PinKind, TablePin, TableVersion};
use serde_json::json;

use super::*;
use crate::fixtures;

const HOUR: u64 = 3_600;

fn now() -> UtcTimestamp {
    parse_instant("2026-11-29T12:00:00Z").unwrap()
}

/// The versioned table `lake.<name>`, whose relation has another name, with `data_as_of` and
/// `fresh`.
fn table(name: &str, data_as_of: Option<&str>, fresh: Option<&str>) -> PublishedTable {
    PublishedTable {
        name: format!("lake.{name}"),
        pin: TablePin {
            kind: PinKind::DucklakeSnapshot,
            snapshot_id: Some("7".to_owned()),
            version: TableVersion::DataToken("7".to_owned()),
        },
        data_as_of: data_as_of.map(str::to_owned),
        fresh: fresh.map(str::to_owned),
        ..PublishedTable::live(
            format!("physical.{name}"),
            "engine".to_owned(),
            "/lake".to_owned(),
        )
    }
}

/// The freshness of the dataset `ZONES`, backed by the tables named `sources`, over a
/// publication of `tables`.
fn zones(sources: &[&str], tables: Vec<PublishedTable>) -> DatasetFreshness {
    let description = json!([{ "name": "ZONES", "fields": [] }]);
    let sources = [DatasetSources {
        dataset: "ZONES".to_owned(),
        sources: sources
            .iter()
            .map(|source| format!("lake.{source}"))
            .collect(),
    }];
    let datasets = freshness(&description, &sources, tables);
    let [dataset] = datasets.try_into().unwrap();
    dataset
}

fn freshness(
    description: &serde_json::Value,
    sources: &[DatasetSources],
    tables: Vec<PublishedTable>,
) -> Vec<DatasetFreshness> {
    let manifest = PublicationManifest {
        published_at: Timestamp::try_from("2026-11-29T11:59:00.000Z".to_owned()).unwrap(),
        readable_until: now(),
        tables,
    };
    ManifestFreshness
        .freshness(
            &fixtures::description(description),
            sources,
            &manifest,
            now(),
        )
        .unwrap()
}

#[test]
fn dis_6_1_dis_6_1a_a_dataset_has_its_age_its_target_and_whether_it_meets_it() {
    let as_of = "2026-11-29T11:58:00.000Z";
    let found = zones(&["zones"], vec![table("zones", Some(as_of), Some("1h"))]);
    let expected = DatasetFreshness {
        dataset: "ZONES".to_owned(),
        data_as_of: Some(as_of.to_owned()),
        target_seconds: Some(HOUR),
        age_seconds: Some(120),
        meets_target: Some(true),
        status: FreshnessStatus::Healthy,
    };
    assert_eq!(found, expected);
}

#[test]
fn dis_6_1a_an_age_equal_to_the_target_meets_it_and_one_second_more_does_not() {
    for (as_of, age, meets) in [
        ("2026-11-29T11:00:00.000Z", HOUR, true),
        ("2026-11-29T10:59:59.500Z", HOUR, true),
        ("2026-11-29T10:59:59.000Z", HOUR + 1, false),
    ] {
        let found = zones(&["zones"], vec![table("zones", Some(as_of), Some("1h"))]);
        assert_eq!(found.age_seconds, Some(age), "{as_of}");
        assert_eq!(found.meets_target, Some(meets), "{as_of}");
    }
}

#[test]
fn dis_6_1a_data_later_than_the_clock_has_age_0() {
    let as_of = "2026-11-29T12:00:05.000Z";
    let found = zones(&["zones"], vec![table("zones", Some(as_of), Some("1h"))]);
    assert_eq!(found.age_seconds, Some(0));
    assert_eq!(found.meets_target, Some(true));
}

#[test]
fn dis_6_1a_without_a_target_nothing_says_whether_it_is_met() {
    let as_of = "2026-11-29T11:00:00.000Z";
    let found = zones(&["zones"], vec![table("zones", Some(as_of), None)]);
    assert_eq!(found.age_seconds, Some(HOUR));
    assert_eq!((found.target_seconds, found.meets_target), (None, None));
}

// Covers: behavior/discover/values-and-freshness.md#12
#[test]
fn dis_6_1b_row_12_the_oldest_instant_the_smallest_target_and_the_worst_status() {
    let recent = table("zones", Some("2026-11-29T11:00:00.000Z"), Some("2h"));
    let old = "2026-11-29T07:00:00.000Z";
    for (health, status) in [
        (TableHealth::Healthy, FreshnessStatus::Healthy),
        (TableHealth::Stale, FreshnessStatus::Stale),
        (TableHealth::Degraded, FreshnessStatus::Degraded),
    ] {
        let delayed = PublishedTable {
            health,
            ..table("regions", Some(old), Some("6h"))
        };
        for order in [["zones", "regions"], ["regions", "zones"]] {
            let found = zones(&order, vec![recent.clone(), delayed.clone()]);
            let expected = DatasetFreshness {
                dataset: "ZONES".to_owned(),
                data_as_of: Some(old.to_owned()),
                target_seconds: Some(2 * HOUR),
                age_seconds: Some(5 * HOUR),
                meets_target: Some(false),
                status,
            };
            assert_eq!(found, expected);
        }
    }
    let stale = PublishedTable {
        health: TableHealth::Stale,
        ..recent.clone()
    };
    let degraded = PublishedTable {
        health: TableHealth::Degraded,
        ..table("regions", None, None)
    };
    let found = zones(&["zones", "regions"], vec![stale, degraded]);
    assert_eq!(found.status, FreshnessStatus::Degraded);
}

#[test]
fn dis_6_1b_one_table_without_an_instant_leaves_the_age_unknown_and_keeps_the_target() {
    let found = zones(
        &["zones", "regions"],
        vec![
            table("zones", Some("2026-11-29T11:00:00.000Z"), Some("2h")),
            table("regions", None, None),
        ],
    );
    let expected = DatasetFreshness {
        target_seconds: Some(2 * HOUR),
        status: FreshnessStatus::Healthy,
        ..unknown("ZONES".to_owned())
    };
    assert_eq!(found, expected);
}

#[test]
fn dis_6_4_row_19_a_live_or_a_missing_table_leaves_the_freshness_unknown() {
    let versioned = table("zones", Some("2026-11-29T11:00:00.000Z"), Some("2h"));
    let live = PublishedTable {
        pin: TablePin::live(),
        ..table("regions", None, None)
    };
    let expected = unknown("ZONES".to_owned());
    let with_live = zones(&["zones", "regions"], vec![versioned.clone(), live]);
    assert_eq!(with_live, expected);
    let missing = zones(&["zones", "regions"], vec![versioned.clone()]);
    assert_eq!(missing, expected);
    assert_eq!(zones(&[], vec![versioned]), expected);
}

#[test]
fn dis_6_5_row_20_the_most_delayed_table_counts_and_only_the_visible_datasets_are_answered() {
    let description = json!([
        { "name": "ZONES", "fields": [] },
        { "name": "NEW", "fields": [] },
    ]);
    let entry = |dataset: &str, sources: &[&str]| DatasetSources {
        dataset: dataset.to_owned(),
        sources: sources.iter().map(|&source| source.to_owned()).collect(),
    };
    let sources = [
        entry("STAFF", &["lake.staff"]),
        entry("ZONES", &["lake.staff", "lake.zones"]),
    ];
    let tables = vec![
        table("zones", Some("2026-11-29T11:00:00.000Z"), None),
        table("staff", Some("2026-11-26T12:00:00.000Z"), None),
    ];
    let found = freshness(&description, &sources, tables);
    let names: Vec<&str> = found.iter().map(|entry| entry.dataset.as_str()).collect();
    assert_eq!(names, ["ZONES", "NEW"], "in the order of the catalog");
    assert_eq!(found[0].age_seconds, Some(3 * 24 * HOUR));
    assert_eq!(found[1], unknown("NEW".to_owned()));
    let answered = format!("{found:?}").to_lowercase();
    assert!(
        !answered.contains("staff") && !answered.contains("lake"),
        "{answered}"
    );
}

#[test]
fn dis_6_1a_a_description_of_another_form_is_not_read() {
    let manifest = PublicationManifest {
        published_at: Timestamp::try_from("2026-11-29T11:59:00.000Z".to_owned()).unwrap(),
        readable_until: now(),
        tables: Vec::new(),
    };
    assert_eq!(
        ManifestFreshness.freshness(b"{}", &[], &manifest, now()),
        None
    );
}
