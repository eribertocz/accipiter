//! What the request path, the executors and the receipt read of a manifest already checked
//! against schema v1: the end of its rollback window and, per table, its logical name, where and
//! how it is read, with its versions, its catalog, its freshness and its health (MG-REQ-0253 to
//! MG-REQ-0259, EXD-4, RCP-2.3 to RCP-2.5a), and the personal columns each table declares in
//! its member `pii` (MG-REQ-1037, AUD-4.5).

use accipiter_ports::{
    PersonalColumns, PinKind, PublishedCatalog, PublishedTable, TableHealth, TablePin,
    TableVersion, UtcTimestamp,
};
use serde_json::Value;

/// The tables of `manifest`, in its order, as it states them, their pin and health parsed once
/// here for the executors and the receipt; `None` when one does not have the form of schema v1.
pub(super) fn tables(manifest: &Value) -> Option<Vec<PublishedTable>> {
    let catalogs = catalogs(manifest)?;
    manifest
        .get("tables")?
        .as_array()?
        .iter()
        .map(|table| table_of(table, &catalogs))
        .collect()
}

/// The personal columns of `manifest`: for each table, by its `physical`, every column its
/// member `pii` lists, whatever its labels; a table without `pii` has none (MG-REQ-1037.1,
/// AUD-4.5). `None` when a table does not have the form of schema v1.
pub(super) fn personal_columns(manifest: &Value) -> Option<PersonalColumns> {
    let mut columns = PersonalColumns::new();
    for table in manifest.get("tables")?.as_array()? {
        let physical = table.get("physical")?.as_str()?;
        let listed = match table.get("pii") {
            None => Vec::new(),
            Some(entries) => entries
                .as_array()?
                .iter()
                .map(|entry| entry.get("column")?.as_str().map(str::to_owned))
                .collect::<Option<Vec<_>>>()?,
        };
        columns.add_table(physical, listed);
    }
    Some(columns)
}

/// The table `table`, with the entry of `catalogs` whose `location` is its own, when exactly one
/// has it (MG-REQ-0254.8, EXD-4.5).
fn table_of(table: &Value, catalogs: &[PublishedCatalog]) -> Option<PublishedTable> {
    let text = |path: &[&str]| -> Option<String> {
        path.iter()
            .try_fold(table, |value, member| value.get(member))?
            .as_str()
            .map(str::to_owned)
    };
    let location = text(&["location"])?;
    let mut named = catalogs
        .iter()
        .filter(|catalog| catalog.location == location);
    let catalog = match (named.next(), named.next()) {
        (Some(catalog), None) => Some(catalog.clone()),
        _ => None,
    };
    Some(PublishedTable {
        name: text(&["name"])?,
        physical: text(&["physical"])?,
        engine: text(&["engine"])?,
        location,
        encrypted: table.get("encrypted")?.as_bool()?,
        pin: TablePin {
            kind: PinKind::from_text(&text(&["pin", "kind"])?)?,
            snapshot_id: text(&["pin", "snapshot_id"]),
            version: TableVersion::from_manifest(
                table.get("live").and_then(Value::as_bool) == Some(true),
                text(&["data_token"]),
            ),
        },
        catalog,
        data_as_of: text(&["freshness", "data_as_of"]),
        fresh: text(&["freshness", "fresh"]),
        health: TableHealth::from_text(&text(&["health", "status"])?)?,
    })
}

/// The entries of `catalogs[]` of `manifest`; `None` when one does not have the form of
/// schema v1.
fn catalogs(manifest: &Value) -> Option<Vec<PublishedCatalog>> {
    manifest
        .get("catalogs")?
        .as_array()?
        .iter()
        .map(|catalog| {
            let text = |name: &str| catalog.get(name)?.as_str().map(str::to_owned);
            Some(PublishedCatalog {
                engine: text("engine")?,
                location: text("location")?,
                snapshot_id: text("snapshot_id")?,
                data_path: text("data_path"),
            })
        })
        .collect()
}

/// `readable_until` of `manifest`: RFC 3339 in UTC with milliseconds and `Z`
/// (MG-REQ-0255, MG-REQ-0296.3), such as `2026-11-29T12:00:00.000Z`.
pub(super) fn readable_until(manifest: &Value) -> Option<UtcTimestamp> {
    let text = manifest.get("readable_until")?.as_str()?;
    let bytes = text.as_bytes();
    let shape = bytes.len() == 24
        && [
            (4, b'-'),
            (7, b'-'),
            (10, b'T'),
            (13, b':'),
            (16, b':'),
            (19, b'.'),
            (23, b'Z'),
        ]
        .iter()
        .all(|(at, expected)| bytes.get(*at) == Some(expected));
    if !shape {
        return None;
    }
    let number = |from: usize, to: usize| -> Option<i64> {
        let digits = text.get(from..to)?;
        digits
            .bytes()
            .all(|byte| byte.is_ascii_digit())
            .then(|| digits.parse().ok())?
    };
    let (year, month, day) = (number(0, 4)?, number(5, 7)?, number(8, 10)?);
    let (hour, minute, second) = (number(11, 13)?, number(14, 16)?, number(17, 19)?);
    let milliseconds = number(20, 23)?;
    let valid = (1..=12).contains(&month)
        && (1..=days_in_month(year, month)).contains(&day)
        && hour < 24
        && minute < 60
        && second < 60;
    if !valid {
        return None;
    }
    let seconds = days_from_civil(year, month, day) * 86_400 + hour * 3_600 + minute * 60 + second;
    let nanoseconds = i128::from(seconds) * 1_000_000_000 + i128::from(milliseconds) * 1_000_000;
    Some(UtcTimestamp::from_unix_nanoseconds(nanoseconds))
}

const fn days_in_month(year: i64, month: i64) -> i64 {
    match month {
        2 if (year % 4 == 0 && year % 100 != 0) || year % 400 == 0 => 29,
        2 => 28,
        4 | 6 | 9 | 11 => 30,
        _ => 31,
    }
}

/// The days from 1970-01-01 to the date (H. Hinnant, `days_from_civil`).
fn days_from_civil(year: i64, month: i64, day: i64) -> i64 {
    let year = if month <= 2 { year - 1 } else { year };
    let era = year.div_euclid(400);
    let year_of_era = year.rem_euclid(400);
    let shifted_month = if month > 2 { month - 3 } else { month + 9 };
    let day_of_year = (153 * shifted_month + 2) / 5 + day - 1;
    let day_of_era = year_of_era * 365 + year_of_era / 4 - year_of_era / 100 + day_of_year;
    era * 146_097 + day_of_era - 719_468
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    /// A table of schema v1 at `location`, with the members `extra` added.
    fn table(location: &str, extra: &Value) -> Value {
        let mut table = json!({"name": "orders", "physical": "gold.main.orders",
            "level": "A", "engine": "ducklake", "location": location, "encrypted": false,
            "live": false, "freshness": {}, "pin": {"kind": "ducklake_snapshot"},
            "quality": {"status": "passed", "passed": 1, "warned": 0, "failed": 0},
            "health": {"status": "healthy"}});
        for (name, value) in extra.as_object().unwrap() {
            table[name] = value.clone();
        }
        table
    }

    #[test]
    fn ses_6_2_the_tables_and_the_window_of_a_manifest_are_read() {
        let manifest = json!({
            "readable_until": "2026-11-29T12:00:00.250Z",
            "catalogs": [],
            "tables": [table("/data/shop.duckdb", &json!({"physical": "shop.orders",
                "engine": "duckdb", "live": true, "pin": {"kind": "live"},
                "freshness": {"data_as_of": "2026-11-28T05:40:00Z", "fresh": "6h"},
                "health": {"status": "stale", "reason": "late"}}))]
        });
        assert_eq!(
            readable_until(&manifest),
            Some(UtcTimestamp::from_unix_nanoseconds(
                1_795_953_600_250_000_000
            ))
        );
        assert_eq!(
            tables(&manifest),
            Some(vec![PublishedTable {
                name: "orders".to_owned(),
                physical: "shop.orders".to_owned(),
                engine: "duckdb".to_owned(),
                location: "/data/shop.duckdb".to_owned(),
                encrypted: false,
                pin: TablePin::live(),
                catalog: None,
                data_as_of: Some("2026-11-28T05:40:00Z".to_owned()),
                fresh: Some("6h".to_owned()),
                health: TableHealth::Stale,
            }])
        );
    }

    #[test]
    fn aud_4_5_every_column_of_pii_is_personal_whatever_its_labels() {
        let manifest = json!({"catalogs": [], "tables": [
            table("x", &json!({"physical": "gold.orders", "pii": [
                {"column": "email", "labels": ["pii"]},
                {"column": "tax_id", "labels": ["pseudonymized"]},
                {"column": "\"Phone\"", "labels": ["pii", "pseudonymized"]}]})),
            table("y", &json!({"physical": "gold.events"}))
        ]});
        let columns = personal_columns(&manifest).unwrap();
        let orders: Vec<&str> = columns
            .of_table("gold.orders")
            .unwrap()
            .iter()
            .map(String::as_str)
            .collect();
        assert_eq!(orders, ["\"Phone\"", "email", "tax_id"]);
        assert!(columns.of_table("gold.events").unwrap().is_empty());
        assert_eq!(columns.of_table("gold.other"), None);
    }

    #[test]
    fn exd_4_5_a_table_carries_its_versions_and_the_catalog_of_its_location() {
        let versioned = |location: &str| {
            table(
                location,
                &json!({"data_token": "3", "pin": {"kind": "ducklake_snapshot", "snapshot_id": "5"}}),
            )
        };
        let catalog = |location: &str, snapshot: &str| json!({"engine": "ducklake", "location": location, "snapshot_id": snapshot});
        let mut with_data_path = catalog("ducklake:/lake/d.ducklake", "8");
        with_data_path["data_path"] = json!("s3://lake/gold/");
        let manifest = json!({
            "catalogs": [catalog("ducklake:/lake/a.ducklake", "5"), with_data_path,
                         catalog("ducklake:/lake/b.ducklake", "6"),
                         catalog("ducklake:/lake/b.ducklake", "7")],
            "tables": [versioned("ducklake:/lake/a.ducklake"), versioned("ducklake:/lake/b.ducklake"),
                       versioned("ducklake:/lake/c.ducklake"), versioned("ducklake:/lake/d.ducklake")]
        });
        let read = tables(&manifest).unwrap();
        assert_eq!(read[0].pin.snapshot_id.as_deref(), Some("5"));
        assert_eq!(read[0].version(), Some("3"));
        assert_eq!(
            read[0].catalog,
            Some(PublishedCatalog {
                engine: "ducklake".to_owned(),
                location: "ducklake:/lake/a.ducklake".to_owned(),
                snapshot_id: "5".to_owned(),
                data_path: None,
            })
        );
        assert_eq!(read[1].catalog, None, "two catalogs with its location");
        assert_eq!(read[2].catalog, None, "no catalog with its location");
        let read_path = read[3]
            .catalog
            .as_ref()
            .and_then(|catalog| catalog.data_path.as_deref());
        assert_eq!(read_path, Some("s3://lake/gold/"));
    }

    #[test]
    fn ses_5_1_a_table_is_live_with_live_true_or_without_a_data_token() {
        let live = |live: bool, token: Option<&str>| {
            let mut extra = json!({ "live": live });
            if let Some(token) = token {
                extra["data_token"] = json!(token);
            }
            let manifest = json!({ "catalogs": [], "tables": [table("x", &extra)] });
            tables(&manifest).unwrap()[0].is_live_table()
        };
        assert!(!live(false, Some("t-1")));
        assert!(live(true, Some("t-1")));
        assert!(live(false, None));
    }

    #[test]
    fn ses_6_2_a_window_outside_the_form_of_mergus_is_not_read() {
        for text in [
            "2026-11-29T12:00:00Z",
            "2026-11-29T12:00:00.000+00:00",
            "2026-02-30T12:00:00.000Z",
            "2026-11-29 12:00:00.000Z",
        ] {
            assert_eq!(
                readable_until(&json!({"readable_until": text})),
                None,
                "{text}"
            );
        }
        let without_name = json!({"catalogs": [], "tables": [{"physical": "a",
            "engine": "duckdb", "location": "x", "encrypted": false, "pin": {"kind": "live"},
            "health": {"status": "healthy"}}]});
        assert_eq!(tables(&without_name), None);
    }

    #[test]
    fn ses_5_1_a_pinned_table_without_a_data_token_is_read_once_as_a_live_table() {
        let pinned = table(
            "x",
            &json!({"live": false, "pin": {"kind": "ducklake_snapshot", "snapshot_id": "5"}}),
        );
        let read = tables(&json!({ "catalogs": [], "tables": [pinned] })).unwrap();
        assert_eq!(read[0].pin.kind, PinKind::DucklakeSnapshot);
        assert_eq!(read[0].pin.snapshot_id.as_deref(), Some("5"));
        assert_eq!(read[0].pin.version, TableVersion::Live);
        assert!(read[0].is_live_table());
    }

    #[test]
    fn ses_6_2_a_pin_kind_or_a_health_outside_schema_v1_is_not_read() {
        for extra in [
            json!({"pin": {"kind": "snapshot"}}),
            json!({"health": {"status": "unknown"}}),
        ] {
            let manifest = json!({ "catalogs": [], "tables": [table("x", &extra)] });
            assert_eq!(tables(&manifest), None, "{extra}");
        }
    }
}
