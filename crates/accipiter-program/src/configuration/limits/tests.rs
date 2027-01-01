use super::*;
use accipiter_identity::RawIdentitySection;

const DEFAULTS: &str = GENERAL_LIMITS;

pub(super) fn findings(text: &str) -> Vec<Found> {
    let mut found = Vec::new();
    form_findings(&text.parse().unwrap(), &mut found);
    found
}

#[test]
fn adm_2_9b_byte_sizes_are_an_integer_and_one_unit_of_powers_of_1024() {
    assert_eq!(byte_size("512MB"), Some(536_870_912));
    assert_eq!(byte_size("0B"), Some(0));
    assert_eq!(byte_size("1KB"), Some(1024));
    assert_eq!(byte_size("2TB"), Some(2 << 40));
    for invalid in [
        "", "MB", "512", "512 MB", "1.5GB", "-1MB", "+1MB", "512mb", "512PB", "512MBB",
    ] {
        assert_eq!(byte_size(invalid), None, "{invalid}");
    }
    assert_eq!(byte_size("17179869184TB"), None);
}

#[test]
fn lim_1_4_no_limit_is_declared_by_role_scope_or_attribute() {
    let reference = include_str!("../../../../../spec/reference/configuration.md");
    let mut in_limits = false;
    let mut keys = 0;
    for line in reference.lines().map(str::trim) {
        if line.starts_with('[') {
            in_limits = line.trim_start_matches('[').starts_with("limits");
            continue;
        }
        let Some((key, _)) = line.split_once('=') else {
            continue;
        };
        if in_limits && !key.trim_start().starts_with('#') {
            keys += 1;
            for word in ["role", "scope", "attribute", "claim"] {
                assert!(!key.contains(word), "{key}");
            }
        }
    }
    assert!(keys > 0);
}

#[test]
fn adm_10_12_lim_1_1_no_general_limit_is_required() {
    assert_eq!(findings("[identity]\nresource = \"r\"\n"), vec![]);
    assert_eq!(findings(DEFAULTS), vec![]);
    let mut table = Table::new();
    crate::configuration::defaults::apply(&mut table);
    assert!(limits(&table, None, 0, &mut Vec::new()).is_some());
}

#[test]
fn lim_1_1_general_limits_outside_their_form_are_not_allowed() {
    let text = DEFAULTS
        .replace("\"512MB\"", "\"512 MB\"")
        .replace("max_rows = 1000000", "max_rows = -1")
        .replace("concurrent_requests = 8", "concurrent_requests = 0");
    assert_eq!(
        findings(&text),
        vec![
            (
                "limits.defaults.max_result_bytes".to_owned(),
                Problem::ValueNotAllowed
            ),
            (
                "limits.defaults.max_rows".to_owned(),
                Problem::ValueNotAllowed
            ),
            (
                "limits.defaults.concurrent_requests".to_owned(),
                Problem::ValueNotAllowed
            ),
        ]
    );
}

#[test]
fn adm_2_9b_counts_and_durations_are_integers_of_at_least_1() {
    for name in COUNT_KEYS {
        let with_value = |value: &str| {
            let (before, rest) = DEFAULTS.split_once(&format!("{name} = ")).unwrap();
            let (_, after) = rest.split_once('\n').unwrap();
            format!("{before}{name} = {value}\n{after}")
        };
        for value in ["0", "-1"] {
            let text = with_value(value);
            assert_eq!(
                findings(&text),
                vec![(format!("limits.defaults.{name}"), Problem::ValueNotAllowed)],
                "{name} = {value}"
            );
        }
        assert_eq!(findings(&with_value("1")), vec![], "{name} = 1");
    }
}

/// `[[identity.issuers]]` of an internal issuer `staff`, with `lines` more.
fn issuer(id: &str, user_type: &str, lane: &str, lines: &str) -> String {
    format!(
        "[[identity.issuers]]\nid = \"{id}\"\nissuer = \"https://{id}.test.example\"\n\
         user_type = \"{user_type}\"\nlane = \"{lane}\"\nadvertise = true\nmax_scopes = []\n{lines}\n"
    )
}

/// What `text` gives with the internal issuer `staff` and the `issuers` given, and what was
/// found.
pub(super) fn read(issuers: &str, text: &str) -> (LimitsSettings, Vec<Found>) {
    let staff = issuer("staff", "internal", "screen", "");
    let text = format!("[identity]\nresource = \"https://a.test.example\"\n{staff}{issuers}{text}");
    let mut table: Table = text.parse().unwrap();
    crate::configuration::defaults::apply(&mut table);
    let raw: RawIdentitySection = table["identity"].clone().try_into().unwrap();
    let identity = IdentitySettings::from_raw(raw).unwrap();
    let mut found = Vec::new();
    form_findings(&table, &mut found);
    let settings = limits(&table, Some(&identity), 0, &mut found).unwrap();
    (settings, found)
}

/// The settings of a configuration without a problem.
pub(super) fn valid(issuers: &str, text: &str) -> LimitsSettings {
    let (settings, found) = read(issuers, text);
    assert_eq!(found, vec![]);
    settings
}

fn processes(settings: &LimitsSettings) -> Vec<(&str, u64)> {
    let lanes = settings.lanes.iter();
    lanes
        .map(|(lane, settings)| (lane.as_str(), settings.workers.get()))
        .collect()
}

// Covers: behavior/limits/lanes-and-fairness.md#21
#[test]
fn lim_2_4a_a_configuration_of_0_8_0_keeps_its_one_lane() {
    let settings = valid("", "[limits.defaults]\nworkers = 2\n");
    assert_eq!(processes(&settings), [("screen", 2)]);
    let settings = valid("", DEFAULTS);
    assert_eq!(processes(&settings), [("screen", 4)]);
    let screen = settings.lane("screen").unwrap();
    assert_eq!(screen.limits, settings.defaults);
    assert_eq!(screen.limits.timeout, Duration::from_secs(30));
    assert_eq!(screen.limits.max_rows, 1_000_000);
    assert_eq!(screen.limits.max_result_bytes, ByteSize::new(512 << 20));
    assert_eq!(screen.limits.requests_per_minute.get(), 120);
    assert_eq!(screen.limits.concurrent_requests.get(), 8);
    assert_eq!(screen.limits.worker_memory, ByteSize::new(4 << 30));
    assert_eq!(screen.limits.worker_temp, ByteSize::new(8 << 30));
    assert_eq!(screen.worker_threads.get(), 4);
    assert_eq!(screen.daily_quota_seconds, None);
    assert_eq!(settings.circuit.failures_to_open.get(), 5);
    assert_eq!(settings.circuit.probe_interval, Duration::from_secs(10));
}

// Covers: behavior/limits/lanes-and-fairness.md#22
#[test]
fn lim_2_5a_a_lane_starts_its_processes_when_an_issuer_uses_it() {
    let two = "[limits.defaults]\nworkers = 2\n";
    let external = issuer("partners", "external", "external", "");
    let screen_and = |lane| vec![("screen", 2), (lane, 1)];
    assert_eq!(processes(&valid(&external, two)), screen_and("external"));
    for issuers in [
        issuer("jobs", "machine", "screen", ""),
        issuer("tools", "internal", "agents", ""),
        issuer(
            "other",
            "internal",
            "screen",
            "machine_clients = [\"report\"]",
        ),
        issuer(
            "other",
            "internal",
            "screen",
            "agent_clients = [\"assistant\"]",
        ),
    ] {
        assert_eq!(processes(&valid(&issuers, two)), screen_and("agents"));
    }
    let declared = "[limits.lanes.agents]\nworkers = 3\n";
    assert_eq!(processes(&valid("", declared)), [("screen", 2)]);
}

#[test]
fn lim_2_4_and_2_4a_a_lane_declares_over_the_general_limits() {
    let external = issuer("partners", "external", "external", "");
    let agents = issuer("tools", "internal", "agents", "");
    let settings = valid(
        &(external + &agents),
        "[limits.lanes.external]\nmax_rows = 7\nworkers = 3\nworker_memory = \"2GB\"\n\
         worker_threads = 5\nqueue_length = 9\nqueue_wait_seconds = 8\ndaily_quota_seconds = 600\n",
    );
    let external = settings.lane("external").unwrap();
    assert_eq!(external.limits.max_rows, 7);
    assert_eq!(external.limits.timeout, settings.defaults.timeout);
    assert_eq!(external.limits.worker_memory, ByteSize::new(2 << 30));
    assert_eq!(
        (external.workers.get(), external.worker_threads.get()),
        (3, 5)
    );
    assert_eq!(external.queue_length.get(), 9);
    assert_eq!(external.queue_wait, Duration::from_secs(8));
    assert_eq!(external.daily_quota_seconds.map(NonZeroU64::get), Some(600));
    let queue = |lane: &str| {
        let lane = settings.lane(lane).unwrap();
        (lane.queue_length.get(), lane.queue_wait.as_secs())
    };
    assert_eq!((queue("screen"), queue("agents")), ((60, 10), (40, 10)));
    let external = issuer("partners", "external", "external", "");
    let settings = valid(&external, "");
    let external = settings.lane("external").unwrap();
    assert_eq!(
        (external.queue_length.get(), external.queue_wait.as_secs()),
        (20, 5)
    );
}

#[test]
fn lim_2_1_there_are_six_lanes_with_the_emergency_one() {
    let issuers =
        issuer("partners", "external", "external", "") + &issuer("tools", "internal", "agents", "");
    let settings = valid(&issuers, "");
    let working: Vec<&str> = settings
        .lanes
        .iter()
        .map(|(lane, _)| lane.as_str())
        .collect();
    assert_eq!(working, ["screen", "external", "agents"]);
    assert_eq!(WORK_LANES, ["background", "warm"]);
}

// Covers: behavior/limits/lanes-and-fairness.md#23
#[test]
fn lim_2_4b_the_lanes_of_a_kind_of_work_have_no_limit_of_a_user() {
    for lane in WORK_LANES {
        for key in USER_KEYS {
            let text = format!("[limits.lanes.{lane}]\n{key} = 1\n");
            let refused = vec![(
                format!("limits.lanes.{lane}.{key}"),
                Problem::ValueNotAllowed,
            )];
            assert_eq!(read("", &text).1, refused);
        }
    }
}

#[test]
fn lim_2_5a_the_lanes_of_a_kind_of_work_start_their_processes_when_there_is_work() {
    let lanes = "[limits.lanes.background]\nworkers = 3\n[limits.lanes.warm]\nworkers = 2\n";
    assert_eq!(processes(&valid("", lanes)), [("screen", 2)]);
    let started = |cache_bytes, text: &str| {
        let mut table: Table = text.parse().unwrap();
        crate::configuration::defaults::apply(&mut table);
        let settings = limits(&table, None, cache_bytes, &mut Vec::new()).unwrap();
        let count = |(lane, workers): (&str, u64)| (lane.to_owned(), workers);
        processes(&settings)
            .into_iter()
            .map(count)
            .collect::<Vec<_>>()
    };
    let lane = |name: &str, workers| (name.to_owned(), workers);
    let jobs = format!("[jobs]\n{lanes}");
    assert_eq!(
        started(0, &jobs),
        [lane("screen", 2), lane("background", 3)]
    );
    assert_eq!(started(1, lanes), [lane("screen", 2), lane("warm", 2)]);
    assert_eq!(
        started(1, "[jobs]\n"),
        [lane("screen", 2), lane("background", 1)]
    );
}

#[test]
fn lim_5_the_queues_of_the_lanes_of_a_kind_of_work_have_their_defaults() {
    assert_eq!(queue_defaults(BACKGROUND), (200, 3_600));
    assert_eq!(queue_defaults(WARM), (1_000, 7_200));
}

#[test]
fn adm_2_9e_the_ends_of_each_range_are_allowed_and_what_is_outside_is_not() {
    let source = "executors.duckdb.sources.gold";
    for (section, key, least, most) in [
        ("limits", "max_in_flight_requests", 16, 100_000),
        ("limits", "slow_client_idle_seconds", 5, 600),
        ("limits.lanes.agents", "queue_length", 1, 100_000),
        ("limits.lanes.external", "queue_wait_seconds", 1, 86_400),
        (
            "limits.lanes.external",
            "daily_quota_seconds",
            1,
            86_400_000,
        ),
        ("limits.lanes.screen", "workers", 1, i64::MAX),
        ("limits.circuit_breaker", "failures_to_open", 1, 1_000),
        ("limits.circuit_breaker", "probe_interval_seconds", 1, 3_600),
        ("deployment", "expected_replicas", 1, i64::MAX),
        (source, "max_concurrent_queries", 1, i64::MAX),
    ] {
        let with = |value: i64| findings(&format!("[{section}]\n{key} = {value}\n"));
        assert_eq!(with(least), vec![], "{section}.{key}");
        assert_eq!(with(most), vec![], "{section}.{key}");
        let outside = vec![(format!("{section}.{key}"), Problem::ValueNotAllowed)];
        for value in [least - 1, -1, most.saturating_add(1)] {
            if !(least..=most).contains(&value) {
                assert_eq!(with(value), outside, "{section}.{key} = {value}");
            }
        }
    }
}

#[test]
fn lim_2_6_the_memory_adds_the_processes_of_the_lanes_in_use_and_the_reserve() {
    let external = issuer("partners", "external", "external", "");
    let text = "[limits]\ntotal_memory_budget = \"8GB\"\n[limits.defaults]\nworkers = 2\n\
                worker_memory = \"2GB\"\n";
    assert_eq!(valid("", text).memory.declared_bytes, 5 << 30);
    let memory = valid(&external, text).memory;
    assert_eq!(memory.declared_bytes, 7 << 30);
    assert_eq!(memory.budget_bytes, Some(8 << 30));
    let reserve = text.replace("[limits]\n", "[limits]\nmain_process_reserve = \"4GB\"\n");
    assert!(valid(&external, &reserve).memory.is_exceeded());
    assert_eq!(valid("", "").memory.budget_bytes, None);
}

#[test]
fn lim_9_1_a_source_may_declare_its_maximum() {
    let text = "[executors.duckdb.sources.gold]\nmax_concurrent_queries = 3\n\
                [executors.duckdb.sources.silver]\n";
    let maximums = valid("", text).sources;
    assert_eq!(maximums["gold"], NonZeroU64::new(3));
    assert_eq!(maximums["silver"], None);
}
