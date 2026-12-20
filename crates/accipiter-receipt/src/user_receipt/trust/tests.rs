use super::*;

/// 2026-11-28T06:10:00Z, in nanoseconds since the Unix epoch.
const DELIVERED: i128 = 1_795_846_200_000_000_000;

fn delivered() -> UtcTimestamp {
    UtcTimestamp::from_unix_nanoseconds(DELIVERED)
}

fn table(name: &str, version: Option<&str>) -> TableRead {
    TableRead {
        table: NonEmptyText::try_from(name.to_owned()).unwrap(),
        version: TableVersion::from_manifest(false, version.map(str::to_owned)),
        data_as_of: None,
        fresh: None,
        health: TableHealth::Healthy,
    }
}

fn fresh(data_as_of: &str, fresh: &str) -> TableRead {
    TableRead {
        data_as_of: Some(data_as_of.to_owned()),
        fresh: Some(fresh.to_owned()),
        ..table("sales", Some("7"))
    }
}

fn sha256_of(text: &str) -> String {
    let mut hex = String::from("sha256:");
    for byte in digest(&SHA256, text.as_bytes()).as_ref() {
        write!(hex, "{byte:02x}").unwrap();
    }
    hex
}

#[test]
fn rcp_2_3_the_hash_covers_the_sorted_names_and_their_data_tokens() {
    let tables = [table("sales", Some("t-2")), table("customers", None)];
    let expected =
        sha256_of(r#"[{"table":"customers","version":null},{"table":"sales","version":"t-2"}]"#);
    assert_eq!(data_versions_hash(&tables).unwrap().as_str(), expected);
    let reordered = [table("customers", None), table("sales", Some("t-2"))];
    assert_eq!(
        data_versions_hash(&reordered).unwrap(),
        data_versions_hash(&tables).unwrap()
    );
}

#[test]
fn rcp_2_3_a_publication_that_changed_one_table_changes_the_hash() {
    let before = [table("a", Some("1")), table("b", Some("1"))];
    let changed = [table("a", Some("2")), table("b", Some("1"))];
    let unchanged = [table("a", Some("1")), table("b", Some("1"))];
    assert_ne!(
        data_versions_hash(&before).unwrap(),
        data_versions_hash(&changed).unwrap()
    );
    assert_eq!(
        data_versions_hash(&before).unwrap(),
        data_versions_hash(&unchanged).unwrap()
    );
}

#[test]
fn rcp_2_4_every_table_versioned_and_no_warning_is_verifiable() {
    let tables = [table("a", Some("1"))];
    let notices = notices(&tables, false, delivered());
    assert_eq!(notices.len(), 0);
    assert_eq!(confidence(&tables, &notices), Confidence::Verifiable);
}

#[test]
fn rcp_2_4_a_warning_over_versioned_tables_is_verifiable_with_warnings() {
    let tables = [table("a", Some("1"))];
    let notices = notices(&tables, true, delivered());
    assert_eq!(notices, [Notice::PastSession]);
    assert_eq!(
        confidence(&tables, &notices),
        Confidence::VerifiableWithWarnings
    );
}

#[test]
fn rcp_2_4_a_live_table_read_is_not_reproducible_with_live_tables() {
    let tables = [table("a", Some("1")), table("b", None)];
    let notices = notices(&tables, false, delivered());
    assert_eq!(notices, [Notice::LiveTables]);
    assert_eq!(confidence(&tables, &notices), Confidence::NotReproducible);
}

#[test]
fn ses_8_1_live_tables_depends_only_on_the_tables_read() {
    assert_eq!(
        notices(&[table("a", Some("1"))], false, delivered()).len(),
        0
    );
    assert_eq!(notices(&[], false, delivered()).len(), 0);
}

#[test]
fn rcp_2_5_warnings_keep_the_order_of_the_closed_list() {
    let mut stale = table("b", None);
    stale.health = TableHealth::Degraded;
    assert_eq!(
        notices(&[stale], true, delivered()),
        [Notice::DataStale, Notice::PastSession, Notice::LiveTables]
    );
}

#[test]
fn rcp_2_5_age_strictly_greater_than_fresh_is_stale() {
    // 30 minutes old against one hour: fresh.
    assert!(!is_stale(&fresh("2026-11-28T05:40:00Z", "1h"), delivered()));
    // Exactly 30 minutes against 30 minutes: not exceeded.
    assert!(!is_stale(
        &fresh("2026-11-28T05:40:00Z", "30m"),
        delivered()
    ));
    // 30 minutes against 29 minutes: exceeded.
    assert!(is_stale(&fresh("2026-11-28T05:40:00Z", "29m"), delivered()));
    // The same instant with an offset.
    assert!(is_stale(
        &fresh("2026-11-28T01:40:00-04:00", "29m"),
        delivered()
    ));
}

#[test]
fn rcp_2_5_a_fresh_outside_the_grammar_is_stale() {
    for text in [
        "6x",
        "06h",
        "0h",
        "+6h",
        "6",
        "h",
        "",
        "6hh",
        "6 h",
        "9223372036854775807d",
    ] {
        assert!(
            is_stale(&fresh("2026-11-28T06:00:00Z", text), delivered()),
            "{text}"
        );
    }
    assert_eq!(fresh_seconds("6h"), Some(21_600));
    assert_eq!(fresh_seconds("1d"), Some(86_400));
    assert_eq!(fresh_seconds("15m"), Some(900));
}

#[test]
fn rcp_2_5_health_other_than_healthy_is_stale_and_no_age_is_not() {
    let mut degraded = table("a", Some("1"));
    degraded.health = TableHealth::Stale;
    assert!(is_stale(&degraded, delivered()));
    let mut without_age = table("a", Some("1"));
    without_age.fresh = Some("1m".to_owned());
    assert!(!is_stale(&without_age, delivered()));
}

#[test]
fn rcp_2_5a_freshness_states_the_oldest_data_as_of_or_null() {
    let mut first = table("a", Some("1"));
    first.data_as_of = Some("2026-11-28T05:40:00Z".to_owned());
    let mut second = table("b", Some("1"));
    second.data_as_of = Some("2026-11-28T02:00:00-04:00".to_owned());
    assert_eq!(
        oldest_data_as_of(&[first.clone(), second.clone()]),
        Nullable::Value(Timestamp::try_from("2026-11-28T05:40:00Z".to_owned()).unwrap())
    );
    second.data_as_of = None;
    assert_eq!(oldest_data_as_of(&[first, second]), Nullable::Null);
    assert_eq!(oldest_data_as_of(&[]), Nullable::Null);
}

#[test]
fn rcp_2_8_repeat_validity_is_the_lower_end_unless_not_reproducible() {
    let early = UtcTimestamp::from_unix_nanoseconds(DELIVERED);
    let late = UtcTimestamp::from_unix_nanoseconds(DELIVERED + 1);
    assert_eq!(
        repeatable_until(Confidence::Verifiable, early, late),
        Some(early)
    );
    assert_eq!(
        repeatable_until(Confidence::VerifiableWithWarnings, late, early),
        Some(early)
    );
    assert_eq!(
        repeatable_until(Confidence::NotReproducible, early, late),
        None
    );
}
