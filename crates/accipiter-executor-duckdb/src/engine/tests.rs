//! EXD-2 and EXD-3 on a real engine, opened in this process.

use std::collections::BTreeMap;
use std::fs;
use std::num::NonZeroU32;
use std::path::PathBuf;

use duckdb::types::Value;

use super::*;
use crate::embedded::{DUCKLAKE, SQLITE};
use crate::preparation::{EXTENSIONS, LaneResources};

mod wide_integers;

/// The settings that the steps of EXD-3.2 and EXD-3.3 set after opening.
const STEP_SETTINGS: [&str; 3] = [
    "allowed_directories",
    "enable_external_access",
    "lock_configuration",
];

/// The part of the engine that `DuckDB` builds as a statically linked extension of its own:
/// its core functions, present in every build. It is not one of the extensions of EXD-2.4.
const ENGINE_CORE: &str = "core_functions";

/// An engine opened with the settings of `preparation` only, without the steps of EXD-3.2.
fn opened_without_steps(preparation: &Preparation) -> Connection {
    let config = preparation
        .opening_settings()
        .into_iter()
        .try_fold(Config::default(), |config, (name, value)| {
            config.with(name, &value)
        })
        .unwrap();
    Connection::open_in_memory_with_flags(config).unwrap()
}

fn temporary(test: &str) -> PathBuf {
    let path = std::env::temp_dir().join(format!("accipiter-engine-{}-{test}", std::process::id()));
    let _ = fs::remove_dir_all(&path);
    fs::create_dir_all(&path).unwrap();
    path
}

fn preparation(test: &str) -> Preparation {
    Preparation::new(
        LaneResources::new(256 << 20, NonZeroU32::new(2).unwrap(), 64 << 20),
        temporary(test),
        temporary(&format!("{test}-extensions")),
        Vec::new(),
    )
}

fn opened(test: &str) -> Engine {
    Engine::open(&preparation(test), EXPECTED_ENGINE_VERSION).unwrap()
}

fn text(engine: &Engine, sql: &str) -> String {
    engine
        .connection()
        .query_row(sql, [], |row| row.get::<_, String>(0))
        .unwrap()
}

fn texts(connection: &Connection, sql: &str) -> Vec<String> {
    let mut statement = connection.prepare(sql).unwrap();
    statement
        .query_map([], |row| row.get::<_, String>(0))
        .unwrap()
        .map(Result::unwrap)
        .collect()
}

fn fails(engine: &Engine, sql: &str) -> bool {
    engine.connection().execute_batch(sql).is_err()
}

fn settings(connection: &Connection) -> BTreeMap<String, Value> {
    let mut statement = connection
        .prepare("SELECT name, value FROM duckdb_settings()")
        .unwrap();
    statement
        .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))
        .unwrap()
        .map(Result::unwrap)
        .collect()
}

#[test]
fn exd_2_1_the_engine_is_the_one_compiled_in() {
    let engine = opened("compiled");
    assert_eq!(engine.version().unwrap(), EXPECTED_ENGINE_VERSION);
    assert_eq!(
        text(&engine, "SELECT library_version FROM pragma_version()"),
        EXPECTED_ENGINE_VERSION
    );
}

#[test]
fn exd_2_2_another_engine_version_does_not_open() {
    let failure = Engine::open(&preparation("version"), "v0.0.1").unwrap_err();
    assert_eq!(
        failure,
        OpenFailure::EngineVersion(EXPECTED_ENGINE_VERSION.to_owned())
    );
}

#[test]
fn exd_2_3_no_extension_is_installed_or_loaded_by_a_query() {
    let engine = opened("install");
    for sql in [
        "INSTALL json",
        "LOAD json",
        "INSTALL httpfs",
        "LOAD httpfs",
        "INSTALL ducklake",
        "FORCE INSTALL ducklake",
        "FORCE INSTALL icu",
        "SET autoinstall_known_extensions = true",
        "SET autoload_known_extensions = true",
        "SELECT * FROM read_json('x.json')",
    ] {
        assert!(fails(&engine, sql), "{sql}");
    }
    assert_eq!(
        text(
            &engine,
            "SELECT current_setting('autoinstall_known_extensions')::VARCHAR"
        ),
        "false"
    );
    assert_eq!(
        text(
            &engine,
            "SELECT current_setting('autoload_known_extensions')::VARCHAR"
        ),
        "false"
    );
}

/// An engine opened with the settings of `preparation` and the steps of EXD-3.2 before
/// `enable_external_access = false`: every extension is loaded, and `duckdb_extensions()`, which
/// reads the extension directory of the engine, can still list them. The steps after it load
/// nothing.
fn loaded_before_external_access_is_off(preparation: &Preparation) -> Connection {
    let connection = opened_without_steps(preparation);
    for step in preparation
        .steps()
        .iter()
        .take_while(|step| **step != Step::DisableExternalAccess)
    {
        let directory =
            extension_directory::of_process(preparation.extension_root(), std::process::id());
        create_extension_directory(&directory).unwrap();
        let sql = statement(step, &directory).unwrap();
        connection.execute_batch(&sql).unwrap();
    }
    connection
}

#[test]
fn exd_2_4b_the_extensions_loaded_are_exactly_icu_parquet_ducklake_and_sqlite() {
    let connection = loaded_before_external_access_is_off(&preparation("extensions"));
    let loaded = texts(
        &connection,
        "SELECT extension_name FROM duckdb_extensions() WHERE loaded ORDER BY extension_name",
    );
    let mut expected = vec![ENGINE_CORE];
    expected.extend(EXTENSIONS);
    expected.sort_unstable();
    assert_eq!(loaded, expected);
    assert!(!loaded.iter().any(|name| name == "httpfs"));
    let compiled = texts(
        &connection,
        "SELECT DISTINCT install_mode FROM duckdb_extensions() \
         WHERE loaded AND extension_name NOT IN ('ducklake', 'sqlite_scanner')",
    );
    assert_eq!(compiled, ["STATICALLY_LINKED"]);
}

#[test]
fn exd_3_5a_the_extension_files_are_held_in_the_extension_directory_of_the_process() {
    let preparation = preparation("extension-directory");
    let engine = Engine::open(&preparation, EXPECTED_ENGINE_VERSION).unwrap();
    let directory =
        extension_directory::of_process(preparation.extension_root(), std::process::id());
    let file = DUCKLAKE.path_in(&directory);
    assert!(file.is_file());
    assert!(SQLITE.path_in(&directory).is_file());
    assert_eq!(fs::read_dir(&directory).unwrap().count(), 2);
    let temporary = fs::read_dir(preparation.temporary_directory()).unwrap();
    assert_eq!(temporary.count(), 0);
    extension_directory::sweep(preparation.extension_root()).unwrap();
    assert!(file.is_file());
    drop(engine);
}

#[test]
fn exd_2_4b_a_changed_embedded_extension_does_not_start_the_engine() {
    let directory = temporary("changed-extension");
    let changed = Step::LoadEmbedded(DUCKLAKE.with_bytes(b"not the signed extension"));
    assert_eq!(
        statement(&changed, &directory),
        Err(OpenFailure::ExtensionHash)
    );
    assert_eq!(fs::read_dir(&directory).unwrap().count(), 0);
}

#[test]
fn exd_2_5_time_zones_come_from_the_icu_of_the_engine() {
    let engine = opened("time-zones");
    let converted = text(
        &engine,
        "SELECT strftime(timezone('America/La_Paz', TIMESTAMPTZ '2026-01-01 12:00:00+00'), \
         '%Y-%m-%d %H:%M')",
    );
    assert_eq!(converted, "2026-01-01 08:00");
}

#[test]
fn exd_3_1_memory_threads_and_temporary_directory_come_from_the_lane() {
    let preparation = preparation("lane");
    let engine = Engine::open(&preparation, EXPECTED_ENGINE_VERSION).unwrap();
    assert_eq!(
        text(&engine, "SELECT current_setting('threads')::VARCHAR"),
        "2"
    );
    assert_eq!(
        text(&engine, "SELECT current_setting('memory_limit')::VARCHAR"),
        "256.0 MiB"
    );
    assert_eq!(
        text(
            &engine,
            "SELECT current_setting('max_temp_directory_size')::VARCHAR"
        ),
        "64.0 MiB"
    );
    assert_eq!(
        PathBuf::from(text(
            &engine,
            "SELECT current_setting('temp_directory')::VARCHAR"
        )),
        *preparation.temporary_directory()
    );
}

#[test]
fn exd_3_2_external_access_is_off_and_only_the_allowed_directories_are_read() {
    let preparation = preparation("access");
    let engine = Engine::open(&preparation, EXPECTED_ENGINE_VERSION).unwrap();
    assert_eq!(
        text(
            &engine,
            "SELECT current_setting('enable_external_access')::VARCHAR"
        ),
        "false"
    );
    let outside = temporary("access-outside").join("rows.csv");
    fs::write(&outside, "n\n1\n").unwrap();
    let inside = preparation.temporary_directory().join("rows.csv");
    fs::write(&inside, "n\n1\n").unwrap();
    let read = |path: &PathBuf| {
        format!(
            "SELECT count(*) FROM read_csv('{}')",
            path.to_string_lossy().replace('\'', "''")
        )
    };
    assert!(fails(&engine, &read(&outside)));
    assert!(!fails(&engine, &read(&inside)));
}

#[test]
fn exd_3_3_the_configuration_is_locked() {
    let engine = opened("locked");
    assert_eq!(
        text(
            &engine,
            "SELECT current_setting('lock_configuration')::VARCHAR"
        ),
        "true"
    );
    for sql in [
        "SET memory_limit = '1GB'",
        "SET threads = 8",
        "SET enable_external_access = true",
        "SET allowed_directories = ['/']",
        "SET lock_configuration = false",
        "SET TimeZone = 'UTC'",
    ] {
        assert!(fails(&engine, sql), "{sql}");
    }
}

#[test]
fn exd_3_4_no_setting_that_affects_results_is_set() {
    let preparation = preparation("settings");
    let names: Vec<&str> = preparation
        .opening_settings()
        .into_iter()
        .map(|(name, _)| name)
        .collect();
    assert_eq!(
        names,
        [
            "autoinstall_known_extensions",
            "autoload_known_extensions",
            "allow_community_extensions",
            "allow_unsigned_extensions",
            "allow_persistent_secrets",
            "memory_limit",
            "threads",
            "temp_directory",
            "max_temp_directory_size",
        ]
    );
    let engine = Engine::open(&preparation, EXPECTED_ENGINE_VERSION).unwrap();
    let prepared = settings(engine.connection());
    let opened = settings(&opened_without_steps(&preparation));
    let defaults = settings(&Connection::open_in_memory().unwrap());
    for (name, value) in &opened {
        if !STEP_SETTINGS.contains(&name.as_str()) {
            assert_eq!(prepared.get(name), Some(value), "{name}");
        }
    }
    for name in [
        "TimeZone",
        "Calendar",
        "default_collation",
        "default_null_order",
        "default_order",
        "integer_division",
    ] {
        assert_eq!(prepared.get(name), defaults.get(name), "{name}");
    }
}

#[test]
fn exd_3_6_the_working_database_is_in_memory_and_empty() {
    let engine = opened("empty");
    let databases = texts(
        engine.connection(),
        "SELECT coalesce(path, '<memory>') FROM duckdb_databases() WHERE NOT internal",
    );
    assert_eq!(databases, ["<memory>"]);
    for sql in [
        "SELECT count(*)::VARCHAR FROM duckdb_tables()",
        "SELECT count(*)::VARCHAR FROM duckdb_views() WHERE NOT internal",
        "SELECT count(*)::VARCHAR FROM duckdb_functions() WHERE NOT internal",
        "SELECT count(*)::VARCHAR FROM duckdb_sequences()",
    ] {
        assert_eq!(text(&engine, sql), "0", "{sql}");
    }
}

/// `path` as an SQL string literal, for the statements of the tests.
fn quoted(path: &std::path::Path) -> String {
    literal(&path.to_string_lossy())
}

#[test]
fn exd_2_4b_a_ducklake_catalog_is_attached_read_only_and_read_by_a_prepared_engine() {
    let catalog = temporary("ducklake-catalog");
    let metadata = catalog.join("metadata.duckdb");
    let data = catalog.join("data");
    fs::create_dir_all(&data).unwrap();
    let attach = format!(
        "ATTACH {} AS lake (TYPE ducklake, DATA_PATH {}",
        quoted(&metadata),
        quoted(&data)
    );
    let writer = loaded_before_external_access_is_off(&preparation("ducklake-writer"));
    writer
        .execute_batch(&format!(
            "{attach}); CREATE TABLE lake.orders (id INTEGER, amount INTEGER); \
             INSERT INTO lake.orders VALUES (1, 10), (2, 32); DETACH lake;"
        ))
        .unwrap();
    drop(writer);
    let reader = Preparation::new(
        LaneResources::new(256 << 20, NonZeroU32::new(2).unwrap(), 64 << 20),
        temporary("ducklake-reader"),
        temporary("ducklake-reader-extensions"),
        vec![catalog.to_string_lossy().into_owned()],
    );
    let engine = Engine::open(&reader, EXPECTED_ENGINE_VERSION).unwrap();
    engine
        .connection()
        .execute_batch(&format!("{attach}, READ_ONLY)"))
        .unwrap();
    assert_eq!(
        text(
            &engine,
            "SELECT sum(amount)::VARCHAR FROM lake.orders WHERE id IN (1, 2)"
        ),
        "42"
    );
    assert!(fails(&engine, "INSERT INTO lake.orders VALUES (3, 1)"));
}
