//! What the executors read of a manifest already checked against schema v1: the end of its
//! rollback window and, per table, where and how it is read, with its versions and its catalog
//! (MG-REQ-0253 to MG-REQ-0255, MG-REQ-0258, EXD-4).

use accipiter_ports::UtcTimestamp;
use serde_json::Value;

/// The kind of the recipe of a table, `pin.kind` (MG-REQ-0253.2).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PinKind {
    /// `ducklake_snapshot`.
    DucklakeSnapshot,
    /// `iceberg_snapshot`.
    IcebergSnapshot,
    /// `delta_version`.
    DeltaVersion,
    /// `parquet_files`.
    ParquetFiles,
    /// `connect`.
    Connect,
    /// `clickhouse_table`: a table of another engine's executor.
    OtherEngineTable,
    /// `live`.
    Live,
}

impl PinKind {
    fn from_text(text: &str) -> Option<Self> {
        Some(match text {
            "ducklake_snapshot" => Self::DucklakeSnapshot,
            "iceberg_snapshot" => Self::IcebergSnapshot,
            "delta_version" => Self::DeltaVersion,
            "parquet_files" => Self::ParquetFiles,
            "connect" => Self::Connect,
            "clickhouse_table" => Self::OtherEngineTable,
            "live" => Self::Live,
            _ => return None,
        })
    }
}

/// One table of a manifest, as the manifest states it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ManifestTable {
    /// `physical`: the physical name of the table.
    pub physical: String,
    /// `engine`: the engine it is read with.
    pub engine: String,
    /// `location`: where it is read from, with no credential.
    pub location: String,
    /// `encrypted`.
    pub encrypted: bool,
    /// `pin.kind`.
    pub pin: PinKind,
    /// Whether it is a live table: `live = true` or no `data_token` (SES-5.1, RCP-2.3).
    pub live: bool,
    /// `pin.snapshot_id` (MG-REQ-0253.2).
    pub snapshot_id: Option<String>,
    /// `data_token`: the catalog version in which the table last changed (MG-REQ-0258).
    pub data_token: Option<String>,
    /// The entry of `catalogs[]` whose `location` is the table's (MG-REQ-0254.8, EXD-4.5);
    /// `None` when no entry, or more than one, has that location.
    pub catalog: Option<ManifestCatalog>,
}

/// One entry of `catalogs[]`, as the manifest states it (MG-REQ-0254.8). The pinned schema
/// has no `data_path`, so none is read (EXD-4.5).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ManifestCatalog {
    /// `engine`.
    pub engine: String,
    /// `location`: the attach string of the metadata catalog, without credentials.
    pub location: String,
    /// `snapshot_id`: decimal digits (MG-REQ-0253.7).
    pub snapshot_id: String,
}

/// The tables of `manifest`, in its order; `None` when one does not have the form of schema v1.
pub(super) fn tables(manifest: &Value) -> Option<Vec<ManifestTable>> {
    let catalogs = catalogs(manifest)?;
    manifest
        .get("tables")?
        .as_array()?
        .iter()
        .map(|table| {
            let text = |name: &str| table.get(name)?.as_str().map(str::to_owned);
            let location = text("location")?;
            let mut named = catalogs
                .iter()
                .filter(|catalog| catalog.location == location);
            let catalog = match (named.next(), named.next()) {
                (Some(catalog), None) => Some(catalog.clone()),
                _ => None,
            };
            Some(ManifestTable {
                physical: text("physical")?,
                engine: text("engine")?,
                location,
                encrypted: table.get("encrypted")?.as_bool()?,
                pin: PinKind::from_text(table.get("pin")?.get("kind")?.as_str()?)?,
                live: table.get("live").and_then(Value::as_bool) == Some(true)
                    || table.get("data_token").is_none(),
                snapshot_id: table
                    .get("pin")?
                    .get("snapshot_id")
                    .and_then(Value::as_str)
                    .map(str::to_owned),
                data_token: text("data_token"),
                catalog,
            })
        })
        .collect()
}

/// The entries of `catalogs[]` of `manifest`; `None` when one does not have the form of
/// schema v1.
fn catalogs(manifest: &Value) -> Option<Vec<ManifestCatalog>> {
    manifest
        .get("catalogs")?
        .as_array()?
        .iter()
        .map(|catalog| {
            let text = |name: &str| catalog.get(name)?.as_str().map(str::to_owned);
            Some(ManifestCatalog {
                engine: text("engine")?,
                location: text("location")?,
                snapshot_id: text("snapshot_id")?,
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

    #[test]
    fn ses_6_2_the_tables_and_the_window_of_a_manifest_are_read() {
        let manifest = json!({
            "readable_until": "2026-11-29T12:00:00.250Z",
            "catalogs": [],
            "tables": [{"physical": "shop.orders", "engine": "duckdb",
                        "location": "/data/shop.duckdb", "encrypted": false,
                        "pin": {"kind": "live"}, "name": "orders"}]
        });
        assert_eq!(
            readable_until(&manifest),
            Some(UtcTimestamp::from_unix_nanoseconds(
                1_795_953_600_250_000_000
            ))
        );
        assert_eq!(
            tables(&manifest),
            Some(vec![ManifestTable {
                physical: "shop.orders".to_owned(),
                engine: "duckdb".to_owned(),
                location: "/data/shop.duckdb".to_owned(),
                encrypted: false,
                pin: PinKind::Live,
                live: true,
                snapshot_id: None,
                data_token: None,
                catalog: None,
            }])
        );
    }

    #[test]
    fn exd_4_5_a_table_carries_its_versions_and_the_catalog_of_its_location() {
        let table = |location: &str| {
            json!({"physical": "gold.main.orders", "engine": "ducklake", "location": location,
                "encrypted": false, "live": false, "data_token": "3",
                "pin": {"kind": "ducklake_snapshot", "snapshot_id": "5"}})
        };
        let catalog = |location: &str, snapshot: &str| json!({"engine": "ducklake", "location": location, "snapshot_id": snapshot});
        let manifest = json!({
            "catalogs": [catalog("ducklake:/lake/a.ducklake", "5"),
                         catalog("ducklake:/lake/b.ducklake", "6"),
                         catalog("ducklake:/lake/b.ducklake", "7")],
            "tables": [table("ducklake:/lake/a.ducklake"), table("ducklake:/lake/b.ducklake"),
                       table("ducklake:/lake/c.ducklake")]
        });
        let read = tables(&manifest).unwrap();
        assert_eq!(read[0].snapshot_id.as_deref(), Some("5"));
        assert_eq!(read[0].data_token.as_deref(), Some("3"));
        assert_eq!(
            read[0].catalog,
            Some(ManifestCatalog {
                engine: "ducklake".to_owned(),
                location: "ducklake:/lake/a.ducklake".to_owned(),
                snapshot_id: "5".to_owned(),
            })
        );
        assert_eq!(read[1].catalog, None, "two catalogs with its location");
        assert_eq!(read[2].catalog, None, "no catalog with its location");
    }

    #[test]
    fn ses_5_1_a_table_is_live_with_live_true_or_without_a_data_token() {
        let table = |live: bool, token: Option<&str>| {
            let mut table = json!({"physical": "a", "engine": "duckdb", "location": "x",
                "encrypted": false, "pin": {"kind": "ducklake_snapshot"}, "live": live});
            if let Some(token) = token {
                table["data_token"] = json!(token);
            }
            tables(&json!({ "catalogs": [], "tables": [table] })).unwrap()[0].live
        };
        assert!(!table(false, Some("t-1")));
        assert!(table(true, Some("t-1")));
        assert!(table(false, None));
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
        let unknown_pin = json!({"tables": [{"physical": "a", "engine": "duckdb",
            "location": "x", "encrypted": false, "pin": {"kind": "other"}}]});
        assert_eq!(tables(&unknown_pin), None);
    }
}
