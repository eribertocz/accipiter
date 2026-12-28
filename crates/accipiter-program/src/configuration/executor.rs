//! The settings of `[executors.duckdb]`: where the engine runs, and when a worker process is
//! replaced (EXD-1.6, EXD-1.7).

use std::num::NonZeroU64;
use std::time::Duration;

use accipiter_executor_duckdb::{
    Deployment, ExecutorMode, ExecutorSettings, InProcessNotAllowed, Recycling,
};
use toml::{Table, Value};

use super::form::table_at;
use super::merged::Found;
use super::problem::Problem;

/// The key of the mode.
const MODE: &str = "executors.duckdb.mode";
/// `worker_max_queries` when the key is absent: the value of the reference.
const DEFAULT_MAX_QUERIES: u64 = 10_000;
/// `worker_max_lifetime_seconds` when the key is absent: the value of the reference.
const DEFAULT_MAX_LIFETIME_SECONDS: u64 = 86_400;
/// `cancel_grace_seconds` when the key is absent: the default of EXD-6.3.
const DEFAULT_CANCEL_GRACE_SECONDS: u64 = 5;

/// The settings of `[executors.duckdb]` for the `environment` of `table`. `in_process` in
/// production without `allow_in_process_in_production = true` is a value not allowed of
/// `executors.duckdb.mode` (EXD-1.6), and so is an unknown mode; a count or a lifetime of zero
/// is a value not allowed of its key, and so is a grace period of zero (EXD-6.3).
pub fn executor(table: &Table, found: &mut Vec<Found>) -> Option<ExecutorSettings> {
    let section = table_at(table, "executors").and_then(|executors| table_at(executors, "duckdb"));
    let value = |key: &str| section.and_then(|section| section.get(key));
    let mode = match value("mode").and_then(Value::as_str) {
        None => Some(ExecutorMode::Workers),
        Some(text) => ExecutorMode::from_text(text),
    };
    let allow = value("allow_in_process_in_production")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    let max_queries = positive(value("worker_max_queries"), DEFAULT_MAX_QUERIES);
    let max_lifetime = positive(
        value("worker_max_lifetime_seconds"),
        DEFAULT_MAX_LIFETIME_SECONDS,
    );
    let cancel_grace = positive(value("cancel_grace_seconds"), DEFAULT_CANCEL_GRACE_SECONDS);
    let deployment = deployment(table);
    let mode_problem = (
        MODE.to_owned(),
        Problem::ValueNotIn(modes(deployment, allow)),
    );
    if mode.is_none() {
        found.push(mode_problem.clone());
    }
    let mut problem = |key: &str| {
        found.push((format!("executors.duckdb.{key}"), Problem::ValueNotAllowed));
    };
    if max_queries.is_none() {
        problem("worker_max_queries");
    }
    if max_lifetime.is_none() {
        problem("worker_max_lifetime_seconds");
    }
    if cancel_grace.is_none() {
        problem("cancel_grace_seconds");
    }
    let recycling = Recycling::new(max_queries?, Duration::from_secs(max_lifetime?.get()));
    let cancel_grace = Duration::from_secs(cancel_grace?.get());
    ExecutorSettings::new(mode?, deployment, allow, recycling, cancel_grace)
        .map_err(|InProcessNotAllowed| found.push(mode_problem))
        .ok()
}

/// The values that `executors.duckdb.mode` accepts in `deployment`: `in_process` in production
/// only when the configuration allows it (EXD-1.6).
fn modes(deployment: Deployment, allow_in_process: bool) -> Vec<&'static str> {
    let mut modes = vec!["workers"];
    if allow_in_process || deployment == Deployment::NotProduction {
        modes.push("in_process");
    }
    modes
}

/// A count of at least one; `default` when absent.
fn positive(value: Option<&Value>, default: u64) -> Option<NonZeroU64> {
    match value {
        None => NonZeroU64::new(default),
        Some(value) => value
            .as_integer()
            .and_then(|integer| u64::try_from(integer).ok())
            .and_then(NonZeroU64::new),
    }
}

/// Production unless `environment` names another one (ADM-2.9, PRI-3).
fn deployment(table: &Table) -> Deployment {
    match table.get("environment").and_then(Value::as_str) {
        Some("test" | "development") => Deployment::NotProduction,
        _ => Deployment::Production,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn settings(text: &str) -> Result<ExecutorSettings, Vec<Found>> {
        let mut found = Vec::new();
        match executor(&text.parse().unwrap(), &mut found) {
            Some(settings) if found.is_empty() => Ok(settings),
            _ => Err(found),
        }
    }

    fn mode_not_allowed() -> Vec<Found> {
        vec![(MODE.to_owned(), Problem::ValueNotIn(vec!["workers"]))]
    }

    #[test]
    fn exd_1_1_without_the_section_the_engine_runs_in_workers() {
        let settings = settings("").unwrap();
        assert_eq!(settings.mode(), ExecutorMode::Workers);
        assert_eq!(
            settings.recycling(),
            Recycling::new(NonZeroU64::new(10_000).unwrap(), Duration::from_hours(24))
        );
    }

    #[test]
    fn exd_1_6_in_process_in_production_is_not_allowed() {
        let text = "[executors.duckdb]\nmode = \"in_process\"\n";
        assert_eq!(settings(text).unwrap_err(), mode_not_allowed());
        let text = format!("environment = \"production\"\n{text}");
        assert_eq!(settings(&text).unwrap_err(), mode_not_allowed());
    }

    #[test]
    fn exd_1_6_in_process_with_the_permission_or_outside_production() {
        let allowed = "[executors.duckdb]\nmode = \"in_process\"\n\
                       allow_in_process_in_production = true\n";
        assert_eq!(settings(allowed).unwrap().mode(), ExecutorMode::InProcess);
        for environment in ["test", "development"] {
            let text = format!(
                "environment = \"{environment}\"\n[executors.duckdb]\nmode = \"in_process\"\n"
            );
            assert_eq!(settings(&text).unwrap().mode(), ExecutorMode::InProcess);
        }
    }

    #[test]
    fn exd_1_6_an_unknown_mode_is_answered_with_those_the_deployment_accepts() {
        for others in [
            "environment = \"test\"\n[executors.duckdb]\n",
            "[executors.duckdb]\nallow_in_process_in_production = true\n",
        ] {
            let accepted = Problem::ValueNotIn(vec!["workers", "in_process"]);
            let found = settings(&format!("{others}mode = \"threads\"\n")).unwrap_err();
            assert_eq!(found, vec![(MODE.to_owned(), accepted)]);
        }
    }

    #[test]
    fn exd_1_7_the_counts_of_recycling_are_positive() {
        let text = "[executors.duckdb]\nworker_max_queries = 0\nworker_max_lifetime_seconds = -1\n\
                    mode = \"threads\"\n";
        let mut found = settings(text).unwrap_err();
        found.sort_by(|left, right| left.0.cmp(&right.0));
        assert_eq!(
            found,
            vec![
                (MODE.to_owned(), Problem::ValueNotIn(vec!["workers"])),
                (
                    "executors.duckdb.worker_max_lifetime_seconds".to_owned(),
                    Problem::ValueNotAllowed
                ),
                (
                    "executors.duckdb.worker_max_queries".to_owned(),
                    Problem::ValueNotAllowed
                ),
            ]
        );
        let text = "[executors.duckdb]\nworker_max_queries = 5\nworker_max_lifetime_seconds = 60\n";
        assert_eq!(
            settings(text).unwrap().recycling(),
            Recycling::new(NonZeroU64::new(5).unwrap(), Duration::from_secs(60))
        );
    }

    #[test]
    fn exd_6_3_the_grace_period_is_five_seconds_by_default_and_positive() {
        assert_eq!(settings("").unwrap().cancel_grace(), Duration::from_secs(5));
        let text = "[executors.duckdb]\ncancel_grace_seconds = 2\n";
        assert_eq!(
            settings(text).unwrap().cancel_grace(),
            Duration::from_secs(2)
        );
        let text = "[executors.duckdb]\ncancel_grace_seconds = 0\n";
        assert_eq!(
            settings(text).unwrap_err(),
            vec![(
                "executors.duckdb.cancel_grace_seconds".to_owned(),
                Problem::ValueNotAllowed
            )]
        );
    }
}
