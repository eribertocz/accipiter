"""Unit tests of the `boundaries` check (ENG-1.5, ENG-1.6, ENG-2.2, ENG-2.4, ENG-4.2, TEC-3.4)."""
import pathlib
import tempfile
import unittest

import check_boundaries
import workspace

ROOT_MANIFEST = '[workspace]\nresolver = "3"\nmembers = ["crates/*"]\n'


def write_workspace(root, crates):
    """Write an invented workspace: `crates` maps a crate name to (dependencies, files)."""
    (root / "Cargo.toml").write_text(ROOT_MANIFEST, encoding="utf-8")
    for name, (dependencies, files) in crates.items():
        directory = root / "crates" / name
        lines = ["[package]", f'name = "{name}"', 'version = "0.1.0"', "", "[dependencies]"]
        lines.extend(f'{dependency} = "=1.0.0"' for dependency in dependencies)
        (directory / "src").mkdir(parents=True)
        (directory / "Cargo.toml").write_text("\n".join(lines) + "\n", encoding="utf-8")
        for relative, text in files.items():
            (directory / relative).parent.mkdir(parents=True, exist_ok=True)
            (directory / relative).write_text(text, encoding="utf-8")


class BoundariesTestCase(unittest.TestCase):
    """Runs the check on an invented workspace written in a temporary directory."""

    def violations(self, crates):
        """Return the violations of an invented workspace."""
        with tempfile.TemporaryDirectory() as directory:
            root = pathlib.Path(directory)
            write_workspace(root, crates)
            return check_boundaries.violations(root)

    def source(self, crate, text, relative="src/lib.rs", dependencies=()):
        """Return the violations of a workspace with one crate holding one source file."""
        return self.violations({crate: (list(dependencies), {relative: text})})


class EngineTests(BoundariesTestCase):
    """Only the executor of an engine names it (ENG-1.5)."""

    def eng_1_5_core_naming_duckdb_fails(self):
        """A crate outside the executors that names `duckdb` fails (components.md case 5)."""
        self.assertEqual(
            self.source("accipiter-core", "use duckdb::Connection;\n"),
            ["ENG-1.5: crates/accipiter-core/src/lib.rs:1 names DuckDB (duckdb)"],
        )

    def eng_1_5_dependency_on_duckdb_fails(self):
        """A crate outside the executors that depends on `duckdb` fails."""
        self.assertEqual(
            self.source("accipiter-cache", "", dependencies=["duckdb"]),
            ["ENG-1.5: crates/accipiter-cache/Cargo.toml depends on DuckDB (duckdb)"],
        )

    def eng_1_5_clickhouse_matching_ignores_case(self):
        """An identifier that contains `ClickHouse` in any case fails outside its executor."""
        self.assertEqual(
            self.source("accipiter-catalog", "struct ClickHouseTable;\n"),
            ["ENG-1.5: crates/accipiter-catalog/src/lib.rs:1 names ClickHouse (ClickHouseTable)"],
        )

    def eng_1_5_duckdb_in_clickhouse_executor_fails(self):
        """One executor does not name the other engine."""
        self.assertEqual(
            self.source("accipiter-executor-clickhouse", "fn f() { duckdb::open(); }\n"),
            ["ENG-1.5: crates/accipiter-executor-clickhouse/src/lib.rs:1 names DuckDB (duckdb)"],
        )

    def eng_1_5_executor_and_worker_pass(self):
        """The DuckDB executor and the worker name DuckDB."""
        crates = {
            "accipiter-executor-duckdb": (["duckdb"], {"src/lib.rs": "use duckdb::Connection;\n"}),
            "accipiter-worker": (["duckdb"], {"src/main.rs": "fn main() { duckdb::open(); }\n"}),
        }
        self.assertEqual(self.violations(crates), [])

    def eng_1_5_clickhouse_without_its_executor_fails(self):
        """No crate names ClickHouse until the version that adds its executor (F-31)."""
        self.assertEqual(
            self.source("accipiter-executor-clickhouse", "use clickhouse::Client;\n"),
            ["ENG-1.5: crates/accipiter-executor-clickhouse/src/lib.rs:1 names ClickHouse (clickhouse)"],
        )

    def eng_1_5_comments_documentation_and_strings_pass(self):
        """Comments, documentation and string literals are not matched."""
        text = (
            "//! Not DuckDB.\n/// Nor ClickHouse.\n// duckdb\n/* clickhouse /* nested duckdb */ */\n"
            'const NAME: &str = "duckdb";\nconst RAW: &str = r#"clickhouse "quoted""#;\n'
            "fn f<'a>(x: &'a str) -> char { 'd' }\n"
        )
        self.assertEqual(self.source("accipiter-core", text), [])

    def eng_1_5_workspace_crate_names_pass(self):
        """Naming the executor crates of this workspace is not naming the engine."""
        self.assertEqual(
            self.source(
                "accipiter-program",
                "use accipiter_executor_duckdb::Executor;\nuse accipiter_executor_clickhouse as c;\n",
                relative="src/main.rs",
                dependencies=["accipiter-executor-duckdb", "accipiter-executor-clickhouse"],
            ),
            [],
        )

    def eng_1_5_tests_directory_is_scanned(self):
        """Test code of a crate is scanned too."""
        crates = {"accipiter-cache": ([], {"src/lib.rs": "", "build.rs": "use duckdb as d;\n"})}
        self.assertEqual(
            self.violations(crates),
            ["ENG-1.5: crates/accipiter-cache/build.rs:1 names DuckDB (duckdb)"],
        )

    def eng_1_5_contract_value_in_listed_file_passes(self):
        """The receipt contract names the engines as values of `engine.dialect`."""
        self.assertEqual(
            self.source(
                "accipiter-contracts",
                "enum Dialect { Duckdb, Clickhouse }\n",
                relative="src/documents/receipt.rs",
            ),
            [],
        )

    def eng_1_5_other_contracts_file_naming_an_engine_fails(self):
        """Only the listed files of `accipiter-contracts` may name an engine."""
        with tempfile.TemporaryDirectory() as directory:
            root = pathlib.Path(directory)
            files = {
                "src/lib.rs": "",
                "src/documents/receipt.rs": "enum Dialect { Duckdb }\n",
                "src/documents/job.rs": "struct DuckDbJob;\n",
            }
            write_workspace(root, {"accipiter-contracts": ([], files)})
            self.assertEqual(
                check_boundaries.violations(root),
                ["ENG-1.5: crates/accipiter-contracts/src/documents/job.rs:1 names DuckDB (DuckDbJob)"],
            )

    def eng_1_5_real_workspace_passes(self):
        """This repository respects every boundary."""
        self.assertEqual(check_boundaries.violations(workspace.REPOSITORY_ROOT), [])


class ProtocolTests(BoundariesTestCase):
    """Only the door of a protocol names its library (ENG-1.6)."""

    def eng_1_6_axum_import_in_core_fails(self):
        """A door-api type used in `accipiter-core` fails."""
        self.assertEqual(
            self.source("accipiter-core", "use axum::Router;\n"),
            ["ENG-1.6: crates/accipiter-core/src/lib.rs:1 names the protocol library axum"],
        )

    def eng_1_6_axum_in_door_api_passes(self):
        """The API door names its own libraries."""
        text = "use axum::Router;\nuse tower_http::cors;\nfn f() -> http::StatusCode { todo() }\n"
        self.assertEqual(
            self.source("accipiter-door-api", text, dependencies=["axum", "hyper", "http", "tower-http"]),
            [],
        )

    def eng_1_6_the_crate_of_http_names_its_libraries(self):
        """What the doors share of HTTP names the same libraries as the API door."""
        text = "use axum::Router;\nuse hyper_util::rt::TokioIo;\nfn f() -> http::StatusCode { todo() }\n"
        dependencies = ["axum", "hyper", "hyper-util", "http", "tower-http"]
        self.assertEqual(self.source("accipiter-http", text, dependencies=dependencies), [])

    def eng_1_6_the_crate_of_functions_knows_no_http(self):
        """What the doors share of a function names no HTTP library."""
        self.assertEqual(
            self.source("accipiter-functions", "use axum::http::HeaderMap;\n", dependencies=["hyper"]),
            [
                "ENG-1.6: crates/accipiter-functions/Cargo.toml depends on the protocol library hyper",
                "ENG-1.6: crates/accipiter-functions/src/lib.rs:1 names the protocol library axum",
            ],
        )

    def eng_1_6_identity_outbound_https_client_passes(self):
        """The ENG-1.6 exception: identity names hyper, hyper-util and hyper-rustls."""
        text = (
            "use hyper::body::Incoming;\nuse hyper_util::rt::TokioExecutor;\n"
            "use hyper_rustls::HttpsConnector;\n"
        )
        dependencies = ["hyper", "hyper-util", "hyper-rustls"]
        self.assertEqual(
            self.source("accipiter-identity", text, relative="src/fetching/client.rs", dependencies=dependencies),
            [],
        )

    def eng_1_6_storage_s3_client_passes(self):
        """The third ENG-1.6 exception: the S3 client of storage names the same libraries."""
        text = (
            "use hyper::body::Incoming;\nuse hyper_util::rt::TokioExecutor;\n"
            "use hyper_rustls::HttpsConnector;\n"
        )
        dependencies = ["hyper", "hyper-util", "hyper-rustls"]
        self.assertEqual(
            self.source("accipiter-storage", text, relative="src/s3/client.rs", dependencies=dependencies),
            [],
        )

    def eng_1_6_program_otlp_client_passes(self):
        """The second ENG-1.6 exception: the OTLP client of the program names the same libraries."""
        text = (
            "use hyper::body::Incoming;\nuse hyper_util::rt::TokioExecutor;\n"
            "use hyper_rustls::HttpsConnector;\n"
        )
        dependencies = ["hyper", "hyper-util", "hyper-rustls"]
        self.assertEqual(
            self.source("accipiter-program", text, relative="src/telemetry/client.rs", dependencies=dependencies),
            [],
        )

    def eng_1_6_storage_other_http_library_fails(self):
        """The storage exception covers only the libraries of the outbound client."""
        self.assertEqual(
            self.source("accipiter-storage", "use axum::Router;\n", dependencies=["tower-http"]),
            [
                "ENG-1.6: crates/accipiter-storage/Cargo.toml depends on the protocol library tower-http",
                "ENG-1.6: crates/accipiter-storage/src/lib.rs:1 names the protocol library axum",
            ],
        )

    def eng_1_6_identity_other_http_library_fails(self):
        """The exception covers exactly the libraries of the outbound client, no other one."""
        self.assertEqual(
            self.source("accipiter-identity", "use axum::Router;\nuse http::Uri;\n", dependencies=["tower-http"]),
            [
                "ENG-1.6: crates/accipiter-identity/Cargo.toml depends on the protocol library tower-http",
                "ENG-1.6: crates/accipiter-identity/src/lib.rs:1 names the protocol library axum",
                "ENG-1.6: crates/accipiter-identity/src/lib.rs:2 names the protocol library http",
            ],
        )

    def eng_1_6_outbound_https_libraries_outside_identity_fail(self):
        """Any other non-door crate naming an HTTP library still fails."""
        for crate in ("accipiter-session", "accipiter-core", "accipiter-door-sql"):
            with self.subTest(crate=crate):
                self.assertEqual(
                    self.source(crate, "use hyper_util::rt;\nuse hyper_rustls::HttpsConnector;\n", dependencies=["hyper"]),
                    [
                        f"ENG-1.6: crates/{crate}/Cargo.toml depends on the protocol library hyper",
                        f"ENG-1.6: crates/{crate}/src/lib.rs:1 names the protocol library hyper_util",
                        f"ENG-1.6: crates/{crate}/src/lib.rs:2 names the protocol library hyper_rustls",
                    ],
                )

    def eng_1_6_door_using_another_protocol_fails(self):
        """A door does not name the library of another door."""
        self.assertEqual(
            self.source("accipiter-door-api", "use tonic::Status;\n", dependencies=["arrow-flight"]),
            [
                "ENG-1.6: crates/accipiter-door-api/Cargo.toml depends on the protocol library arrow-flight",
                "ENG-1.6: crates/accipiter-door-api/src/lib.rs:1 names the protocol library tonic",
            ],
        )

    def eng_1_6_sql_libraries_fail_without_their_door(self):
        """No crate names the libraries of the SQL door until its version (F-31)."""
        self.assertEqual(
            self.source("accipiter-door-sql", "use arrow_flight::Ticket;\n", dependencies=["tonic"]),
            [
                "ENG-1.6: crates/accipiter-door-sql/Cargo.toml depends on the protocol library tonic",
                "ENG-1.6: crates/accipiter-door-sql/src/lib.rs:1 names the protocol library arrow_flight",
            ],
        )

    def eng_1_6_dependency_outside_door_fails(self):
        """A crate that is not the door of a protocol and depends on its library fails."""
        self.assertEqual(
            self.source("accipiter-program", "", relative="src/main.rs", dependencies=["tonic"]),
            ["ENG-1.6: crates/accipiter-program/Cargo.toml depends on the protocol library tonic"],
        )

    def eng_1_6_plain_identifier_passes(self):
        """A local name equal to a library, not used as a path, passes."""
        text = "struct Config { http: u16 }\nfn f(c: Config) -> u16 { c.http }\nuse other::http::Thing;\n"
        self.assertEqual(self.source("accipiter-program", text, relative="src/main.rs"), [])

    def eng_2_2_core_naming_a_concrete_component_library_fails(self):
        """The core names no engine nor protocol library: it knows no concrete component."""
        self.assertEqual(
            self.source("accipiter-core", "extern crate hyper;\nuse clickhouse;\n"),
            [
                "ENG-1.6: crates/accipiter-core/src/lib.rs:1 names the protocol library hyper",
                "ENG-1.5: crates/accipiter-core/src/lib.rs:2 names ClickHouse (clickhouse)",
            ],
        )


class ClockTests(BoundariesTestCase):
    """Only the real clock reads the system time (ENG-4.2)."""

    def eng_4_2_system_time_outside_clock_fails(self):
        """A direct `SystemTime::now()` outside the real clock fails (standards.md case 1)."""
        self.assertEqual(
            self.source("accipiter-core", "fn f() { let _ = std::time::SystemTime::now(); }\n"),
            ["ENG-4.2: crates/accipiter-core/src/lib.rs:1 reads the system time (SystemTime::now)"],
        )

    def eng_4_2_every_clock_read_fails(self):
        """`Instant::now`, `UNIX_EPOCH` and the clock calls of `chrono` and `time` fail."""
        text = (
            "fn a() { Instant::now(); }\nfn b() { UNIX_EPOCH; }\nfn c() { chrono::Utc::now(); }\n"
            "fn d() { Local :: now(); }\nfn e() { time::OffsetDateTime::now_utc(); }\n"
            "fn f() { OffsetDateTime::now_local(); }\n"
        )
        self.assertEqual(
            [message.split(" ", 2)[1] for message in self.source("accipiter-audit", text)],
            [f"crates/accipiter-audit/src/lib.rs:{line}" for line in range(1, 7)],
        )

    def eng_4_2_ports_outside_real_clock_fails(self):
        """Inside `accipiter-ports`, only the file of the real clock reads the time."""
        self.assertEqual(
            self.source("accipiter-ports", "fn f() { Instant::now(); }\n", relative="src/randomness.rs"),
            ["ENG-4.2: crates/accipiter-ports/src/randomness.rs:1 reads the system time (Instant::now)"],
        )

    def eng_4_2_real_clock_passes(self):
        """The real clock reads the system time."""
        text = "fn f() { SystemTime::now().duration_since(UNIX_EPOCH); Instant::now(); }\n"
        crates = {"accipiter-ports": ([], {"src/lib.rs": "mod clock;\n"})}
        with tempfile.TemporaryDirectory() as directory:
            root = pathlib.Path(directory)
            write_workspace(root, crates)
            (root / "crates/accipiter-ports/src/clock").mkdir()
            (root / "crates/accipiter-ports/src/clock/system.rs").write_text(text, encoding="utf-8")
            self.assertEqual(check_boundaries.violations(root), [])

    def eng_2_4_component_reading_time_fails(self):
        """A component takes the clock from `ports`, never from the system."""
        self.assertEqual(
            self.source("accipiter-limits", "use std::time::Instant;\nfn f() { Instant::now(); }\n"),
            ["ENG-4.2: crates/accipiter-limits/src/lib.rs:2 reads the system time (Instant::now)"],
        )


class RandomnessTests(BoundariesTestCase):
    """Only the real randomness of `accipiter-ports` generates randomness (ENG-4.2)."""

    def eng_4_2_randomness_outside_ports_fails(self):
        """`rand`, `getrandom`, `fastrand` and `aws_lc_rs::rand` fail outside `ports`."""
        text = "use rand::Rng;\nfn f() { getrandom::fill(); fastrand::u8(..); }\nuse aws_lc_rs::rand::fill;\n"
        self.assertEqual(
            self.source("accipiter-session", text, dependencies=["rand"]),
            [
                "ENG-4.2: crates/accipiter-session/Cargo.toml depends on the randomness library rand",
                "ENG-4.2: crates/accipiter-session/src/lib.rs:1 generates randomness (rand)",
                "ENG-4.2: crates/accipiter-session/src/lib.rs:2 generates randomness (getrandom)",
                "ENG-4.2: crates/accipiter-session/src/lib.rs:2 generates randomness (fastrand)",
                "ENG-4.2: crates/accipiter-session/src/lib.rs:3 generates randomness (aws_lc_rs::rand)",
            ],
        )

    def eng_4_2_other_aws_lc_modules_pass(self):
        """Signing with `aws_lc_rs` is not generating randomness."""
        self.assertEqual(self.source("accipiter-receipt", "use aws_lc_rs::signature;\n"), [])

    def eng_4_2_real_randomness_passes(self):
        """The file of the real randomness generates randomness."""
        self.assertEqual(
            self.source("accipiter-ports", "use aws_lc_rs::rand::fill;\n", relative="src/randomness/system.rs"),
            [],
        )

    def eng_4_2_ports_outside_real_randomness_fails(self):
        """Inside `accipiter-ports`, only the file of the real randomness generates it."""
        self.assertEqual(
            self.source("accipiter-ports", "use aws_lc_rs::rand::fill;\n", relative="src/request_id.rs"),
            ["ENG-4.2: crates/accipiter-ports/src/request_id.rs:1 generates randomness (aws_lc_rs::rand)"],
        )

    def eng_4_2_ports_depending_on_a_randomness_library_fails(self):
        """The real randomness uses `aws-lc-rs` (TEC-3.1): `ports` depends on no other generator."""
        self.assertEqual(
            self.source("accipiter-ports", "", relative="src/randomness/system.rs", dependencies=["getrandom"]),
            ["ENG-4.2: crates/accipiter-ports/Cargo.toml depends on the randomness library getrandom"],
        )


class OpenTelemetryTests(BoundariesTestCase):
    """The OpenTelemetry crates are used in one crate only (TEC-3.4)."""

    def tec_3_4_program_names_opentelemetry(self):
        """The program depends on and names the OpenTelemetry crates."""
        text = "use opentelemetry::KeyValue;\nuse opentelemetry_sdk::Resource;\nuse opentelemetry_otlp::Protocol;\n"
        dependencies = ["opentelemetry", "opentelemetry_sdk", "opentelemetry-otlp", "opentelemetry-http", "tracing"]
        self.assertEqual(
            self.source("accipiter-program", text, relative="src/telemetry.rs", dependencies=dependencies),
            [],
        )

    def tec_3_4_another_crate_naming_opentelemetry_fails(self):
        """Any other crate that names or depends on an OpenTelemetry crate fails."""
        text = "use opentelemetry::KeyValue;\nfn f() { opentelemetry_sdk::Resource::builder(); }\n"
        self.assertEqual(
            self.source("accipiter-identity", text, dependencies=["opentelemetry-otlp", "tracing-opentelemetry"]),
            [
                "TEC-3.4: crates/accipiter-identity/Cargo.toml depends on OpenTelemetry (opentelemetry-otlp)",
                "TEC-3.4: crates/accipiter-identity/Cargo.toml depends on OpenTelemetry (tracing-opentelemetry)",
                "TEC-3.4: crates/accipiter-identity/src/lib.rs:1 names OpenTelemetry (opentelemetry)",
                "TEC-3.4: crates/accipiter-identity/src/lib.rs:2 names OpenTelemetry (opentelemetry_sdk)",
            ],
        )

    def tec_3_4_tracing_and_plain_words_pass(self):
        """The `tracing` facade, and the word in a string or a comment, pass in any crate."""
        text = 'use tracing::info;\n// opentelemetry is used by the program\nconst S: &str = "opentelemetry";\n'
        self.assertEqual(self.source("accipiter-door-api", text, dependencies=["tracing"]), [])


if __name__ == "__main__":
    unittest.main()
