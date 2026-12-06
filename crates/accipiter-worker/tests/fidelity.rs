//! EXD-8: every Menura conformance case with an expected result runs through the complete
//! executor (worker processes, channel, conversion of parameters and of types) and matches.
//!
//! The cases and their models are read from the Menura checkout fetched at the pinned commit,
//! and their plans from what `scripts/ci/fidelity_plans.py` compiled with the command line of
//! that same commit (TST-3.5); nothing of them is copied here. Each model's `data.sql` fills a
//! `DuckDB` file, with the session settings of Menura CS-4.2 and one more file for each catalog
//! of a three-part source; each relation is a `live` `duckdb` table of the publication.
//!
//! The test is run by `just fidelity`, which fetches and compiles first. Without the compiled
//! plans it prints one skip line, or fails when `CI` is set.

#![cfg(test)]

mod common;
mod fidelity_support;

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::Duration;

use accipiter_executor_duckdb::fixtures::create_database;
use accipiter_executor_duckdb::{ExecutablePlan, PublishedTable, RecordBatch, WorkerPool};
use common::{
    Context, data_directory, declaration, limits, live_table, pool_of, publication, run_in,
};
use fidelity_support::{actual_rows, csv, expected_cell, same, sorted};

/// The Menura commit Accipiter pins (TEC-3).
const MENURA_COMMIT: &str = "eee4a1b059b37b569ba2580816ba82cced80f5be";
/// The session settings under which Menura fills the data of a case (Menura CS-4.2).
const MENURA_SESSION: &str =
    "LOAD icu; SET TimeZone = 'America/La_Paz'; SET integer_division = true;";

fn workspace() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("..").join("..")
}

/// One entry of `cases.json`.
#[derive(Debug, serde::Deserialize)]
struct Case {
    id: String,
    model: PathBuf,
    rows: PathBuf,
    row_order: String,
    tolerance: Option<f64>,
    plan: Option<PathBuf>,
    compile_error: Option<String>,
}

fn cases() -> Option<Vec<Case>> {
    let index = workspace()
        .join("target/upstream/fidelity")
        .join(MENURA_COMMIT)
        .join("cases.json");
    let text = fs::read_to_string(index).ok()?;
    Some(serde_json::from_str(&text).unwrap())
}

/// The tables of the model at `model`, filled in `DuckDB` files under `directory`.
fn model_tables(model: &Path, directory: &Path) -> Vec<PublishedTable> {
    let schema: serde_json::Value =
        serde_json::from_str(&fs::read_to_string(model.join("catalog-schema.json")).unwrap())
            .unwrap();
    let sources: Vec<String> = schema["relations"]
        .as_array()
        .unwrap()
        .iter()
        .map(|relation| relation["source"].as_str().unwrap().to_owned())
        .collect();
    let name = model.file_name().unwrap().to_string_lossy().into_owned();
    let default = directory.join(format!("{name}.duckdb"));
    let mut catalogs = BTreeMap::new();
    for source in &sources {
        let parts: Vec<&str> = source.split('.').collect();
        if parts.len() == 3 {
            let file = directory.join(format!("{name}.{}.duckdb", parts[0]));
            catalogs.insert(parts[0].to_owned(), file);
        }
    }
    let attached: Vec<(&str, &Path)> = catalogs
        .iter()
        .map(|(catalog, file)| (catalog.as_str(), file.as_path()))
        .collect();
    let script = format!(
        "{MENURA_SESSION}\n{}",
        fs::read_to_string(model.join("data.sql")).unwrap()
    );
    create_database(&default, &attached, &script).unwrap();
    sources
        .iter()
        .map(|source| {
            let catalog = source.split('.').next().unwrap();
            let file = match source.split('.').count() {
                3 => &catalogs[catalog],
                _ => &default,
            };
            live_table(source, file)
        })
        .collect()
}

/// Runs one case; returns why it does not match, if it does not.
fn check(pool: &WorkerPool, case: &Case, tables: Vec<PublishedTable>) -> Result<(), String> {
    let plan = ExecutablePlan::from_json(&fs::read(case.plan.as_ref().unwrap()).unwrap()).unwrap();
    let context = Context {
        publication: publication(tables),
        limits: limits(
            Duration::from_millis(plan.limits.timeout_ms),
            plan.limits.max_rows.unwrap_or(u64::MAX),
        ),
        ..Context::default()
    };
    let batches = run_in(pool, &plan, &context).map_err(|error| {
        let detail = error
            .engine_message()
            .map(|message| message.restricted_detail().to_owned());
        format!("{error:?} {}", detail.unwrap_or_default())
    })?;
    compare(&plan, &batches, case)
}

fn compare(plan: &ExecutablePlan, batches: &[RecordBatch], case: &Case) -> Result<(), String> {
    let lines = csv(&fs::read_to_string(&case.rows).unwrap());
    let header: Vec<String> = lines[0]
        .iter()
        .map(|field| field.clone().unwrap_or_default())
        .collect();
    let names: Vec<String> = plan
        .result_schema
        .iter()
        .map(|column| column.name.clone())
        .collect();
    if header != names {
        return Err(format!("header {header:?} is not {names:?}"));
    }
    let Some(first) = batches.first() else {
        return if lines.len() == 1 {
            Ok(())
        } else {
            Err("no batch".to_owned())
        };
    };
    let schema = first.schema();
    let expected: Vec<Vec<_>> = lines[1..]
        .iter()
        .map(|line| {
            line.iter()
                .zip(schema.fields())
                .map(|(field, column)| expected_cell(field.as_ref(), column.data_type()))
                .collect()
        })
        .collect();
    let mut actual = actual_rows(batches);
    let mut expected = expected;
    if case.row_order == "any" {
        actual = sorted(actual);
        expected = sorted(expected);
    }
    let matches = actual.len() == expected.len()
        && actual.iter().zip(&expected).all(|(left, right)| {
            left.len() == right.len()
                && left
                    .iter()
                    .zip(right)
                    .all(|(left, right)| same(left, right, case.tolerance))
        });
    if matches {
        Ok(())
    } else {
        Err(format!("rows {actual:?} are not {expected:?}"))
    }
}

#[test]
#[ignore = "needs the plans compiled by `just fidelity`"]
fn exd_8_1_every_menura_case_with_rows_matches_through_the_complete_executor() {
    let Some(cases) = cases() else {
        assert!(
            std::env::var_os("CI").is_none(),
            "the compiled plans of EXD-8.1 are missing"
        );
        println!("skip fidelity (the compiled plans are missing: run just fidelity)");
        return;
    };
    let declaration = declaration("fidelity", 1, 100_000);
    let directory = data_directory(&declaration);
    let (pool, _) = pool_of(declaration);
    let mut models: BTreeMap<PathBuf, Vec<PublishedTable>> = BTreeMap::new();
    let mut failures = Vec::new();
    for case in &cases {
        if let Some(code) = &case.compile_error {
            failures.push(format!("{}: Menura does not compile it ({code})", case.id));
            continue;
        }
        let tables = models
            .entry(case.model.clone())
            .or_insert_with(|| model_tables(&case.model, &directory))
            .clone();
        if let Err(reason) = check(&pool, case, tables) {
            failures.push(format!("{}: {reason}", case.id));
        }
    }
    println!(
        "fidelity: {} of {} cases match",
        cases.len() - failures.len(),
        cases.len()
    );
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

#[test]
fn exd_8_2_the_fidelity_test_follows_the_pinned_versions() {
    let script = fs::read_to_string(workspace().join("scripts/ci/fetch_upstream.py")).unwrap();
    assert!(script.contains(MENURA_COMMIT));
    let justfile = fs::read_to_string(workspace().join("justfile")).unwrap();
    assert!(justfile.contains("fidelity:"));
}
