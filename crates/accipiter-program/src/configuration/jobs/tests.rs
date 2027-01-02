use super::*;
use crate::configuration::cache::cache;
use crate::configuration::defaults;
use crate::configuration::limits::limits;

const JOBS: &str = "[jobs]\nencryption_key = \"secret:jobs\"\n\
                    max_stored_bytes_per_user = \"1GB\"\nmax_stored_bytes_total = \"2GB\"\n";

/// What is read of `text` with every default, and every problem found, the missing keys first.
fn read(text: &str) -> (Option<JobsConfiguration>, Vec<Found>) {
    let mut table: Table = text.parse().unwrap();
    defaults::apply(&mut table);
    let mut found = Vec::new();
    form_findings(&table, &mut found);
    let cache = cache(&table, &mut found);
    let limits = limits(&table, None, 0, &mut found);
    let jobs = jobs(
        &table,
        limits.as_ref(),
        &cache,
        BatchSettings::default(),
        &mut found,
    );
    (jobs, found)
}

fn found(text: &str) -> Vec<Found> {
    read(text).1
}

fn not_allowed(key: &str) -> Vec<Found> {
    vec![(key.to_owned(), Problem::ValueNotAllowed)]
}

#[test]
fn job_1_6_without_the_section_there_are_no_jobs() {
    assert_eq!(read(""), (None, Vec::new()));
}

#[test]
fn job_1_6_the_section_requires_its_key_and_its_quotas() {
    let (jobs, problems) = read("[jobs]\n");
    assert_eq!(jobs, None);
    let missing = REQUIRED.map(|key| (format!("jobs.{key}"), Problem::Required));
    assert_eq!(problems, missing);
}

#[test]
fn job_1_6_the_other_keys_have_their_defaults() {
    let (jobs, problems) = read(JOBS);
    assert_eq!(problems, Vec::new());
    let jobs = jobs.unwrap();
    assert_eq!(jobs.key, secret_reference("secret:jobs").unwrap());
    let expected = JobSettings {
        result_ttl: Duration::from_hours(24),
        max_concurrent_per_user: 4,
        max_stored_bytes_per_user: 1 << 30,
        max_stored_bytes_total: 2 << 30,
        requeue_on_interruption: 1,
        status_wait_max: Duration::from_secs(30),
        workers: 1,
        queue_length: 200,
        queue_wait: Duration::from_hours(1),
        // Those of the lane, which are below the 100 000 000 rows and 8 GB of the section.
        exports: ExportSettings {
            parquet: true,
            arrow: true,
            max_rows: 1_000_000,
            max_bytes: 512 << 20,
            file_ttl: Duration::from_hours(24),
        },
        pages: PageSettings {
            max_page_rows: 10_000,
            idle_ttl: Duration::from_mins(30),
            max_ttl: Duration::from_hours(4),
        },
        batches: BatchSettings::default(),
        one_replica: false,
        times: JobTimes::default(),
    };
    assert_eq!(jobs.settings, expected);
}

#[test]
fn lim_2_4b_the_jobs_take_the_processes_and_the_queue_of_their_lane() {
    let lane = "[limits.lanes.background]\nworkers = 3\nqueue_length = 7\nqueue_wait_seconds = 9\n";
    let settings = read(&format!("{JOBS}{lane}")).0.unwrap().settings;
    assert_eq!((settings.workers, settings.queue_length), (3, 7));
    assert_eq!(settings.queue_wait, Duration::from_secs(9));
}

#[test]
fn job_1_4_each_number_is_in_its_range() {
    for (key, least, most) in [
        ("result_ttl_seconds", 60, 604_800),
        ("max_concurrent_per_user", 1, 100),
        ("requeue_on_interruption", 0, 5),
        ("status_wait_max_seconds", 1, 60),
    ] {
        let with = |value: i64| found(&format!("{JOBS}{key} = {value}\n"));
        for value in [least, most] {
            assert_eq!(with(value), Vec::new(), "{key} = {value}");
        }
        for value in [least - 1, most + 1] {
            let path = format!("jobs.{key}");
            assert_eq!(with(value), not_allowed(&path), "{key} = {value}");
        }
    }
}

#[test]
fn job_1_4_the_quotas_fit_in_the_work_place_beside_the_shared_cache() {
    // 80 % of 1000 MB is 800 MB, of which the shared tier takes 100.
    let places = "[storage.work]\nmax_bytes = \"1000MB\"\n[cache.memory]\nmax_bytes = 67108864\n\
                  [cache.shared]\nmax_bytes = 104857600\nencryption_key = \"secret:cache\"\n";
    let with = |user: &str, total: &str| {
        let jobs = JOBS.replace("1GB", user).replace("2GB", total);
        found(&format!("{jobs}{places}"))
    };
    assert_eq!(with("700MB", "700MB"), Vec::new());
    let total = "jobs.max_stored_bytes_total";
    assert_eq!(with("1MB", "701MB"), not_allowed(total));
    assert_eq!(with("1MB", "many"), not_allowed(total));
    let user = "jobs.max_stored_bytes_per_user";
    assert_eq!(with("701MB", "700MB"), not_allowed(user));
    assert_eq!(with("0B", "700MB"), not_allowed(user));
}

#[test]
fn job_5_2_an_export_is_not_above_its_lane() {
    let with = |line: &str| found(&format!("{JOBS}[jobs.exports]\n{line}\n"));
    for line in [
        "formats = [\"arrow\"]",
        "max_rows = 1000000",
        "max_bytes = \"512MB\"",
        "file_ttl_seconds = 604800",
    ] {
        assert_eq!(with(line), Vec::new(), "{line}");
    }
    for (line, key) in [
        ("max_rows = 1000001", "max_rows"),
        ("max_rows = 0", "max_rows"),
        ("max_bytes = \"513MB\"", "max_bytes"),
        ("file_ttl_seconds = 59", "file_ttl_seconds"),
    ] {
        let path = format!("jobs.exports.{key}");
        assert_eq!(with(line), not_allowed(&path), "{line}");
    }
    let unknown = vec![(
        "jobs.exports.formats".to_owned(),
        Problem::ValueNotIn(FORMATS.to_vec()),
    )];
    assert_eq!(with("formats = [\"csv\"]"), unknown);
}

#[test]
fn job_5_2_the_exports_and_the_pages_are_what_their_sections_say() {
    let sections = "[jobs.exports]\nformats = [\"arrow\"]\nmax_rows = 9\nmax_bytes = \"1MB\"\n\
                    file_ttl_seconds = 90\n[jobs.pages]\nmax_page_rows = 7\n\
                    idle_ttl_seconds = 80\nmax_ttl_seconds = 100\n";
    let settings = read(&format!("{JOBS}{sections}")).0.unwrap().settings;
    let exports = ExportSettings {
        parquet: false,
        arrow: true,
        max_rows: 9,
        max_bytes: 1 << 20,
        file_ttl: Duration::from_secs(90),
    };
    assert_eq!(settings.exports, exports);
    let pages = PageSettings {
        max_page_rows: 7,
        idle_ttl: Duration::from_secs(80),
        max_ttl: Duration::from_secs(100),
    };
    assert_eq!(settings.pages, pages);
}

#[test]
fn job_6_2_a_set_of_pages_lives_no_longer_than_a_result() {
    let with = |line: &str| {
        found(&format!(
            "{JOBS}result_ttl_seconds = 3600\n[jobs.pages]\n{line}\n"
        ))
    };
    for line in [
        "max_page_rows = 100000",
        "max_ttl_seconds = 3600",
        "idle_ttl_seconds = 3600",
        "max_ttl_seconds = 90\nidle_ttl_seconds = 90",
    ] {
        assert_eq!(with(line), Vec::new(), "{line}");
    }
    for (line, key) in [
        ("max_page_rows = 100001", "max_page_rows"),
        ("max_ttl_seconds = 3601", "max_ttl_seconds"),
        ("idle_ttl_seconds = 59", "idle_ttl_seconds"),
        (
            "max_ttl_seconds = 90\nidle_ttl_seconds = 91",
            "idle_ttl_seconds",
        ),
    ] {
        let path = format!("jobs.pages.{key}");
        assert_eq!(with(line), not_allowed(&path), "{line}");
    }
}
