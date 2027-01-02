# Repository tasks. Each check prints one line, `ok <name>` or `FAIL <name>`, and only a
# failure prints its detail (FLU-13.5).

run := "python3 scripts/ci/run.py"

# Run every check, in order, and fail if any of them fails. The signed extensions are fetched
# first, since every check that compiles needs them (EXD-2.4).
check: ducklake
    #!/usr/bin/env bash
    status=0
    for name in format lint unsafe size test dependencies dependency-graph contracts fingerprint-reference spec-structure rule-coverage error-registry boundaries openapi; do
        just "$name" || status=1
    done
    exit "$status"

# The signed extensions of the DuckDB project, `ducklake` and `sqlite_scanner` (the recipe keeps
# its name, which the allowlist of agent sessions names), for this platform, or for `platform` (`linux_amd64`, `osx_amd64`, `osx_arm64` or `windows_amd64`), each
# fetched from the address that `crates/accipiter-executor-duckdb/extensions.pins` pins,
# decompressed, checked against its pinned SHA-256 and written to `extensions/<platform>/`
# (EXD-2.4, decisions 0096 and 0103). Any difference fails. It runs before compilation: the
# build never downloads anything. A download that fails is tried at most three times. A file
# already there with the pinned hash is kept.
ducklake platform="":
    #!/usr/bin/env bash
    set -euo pipefail
    platform="{{platform}}"
    if [ -z "$platform" ]; then
        case "$(uname -s)-$(uname -m)" in
            Linux-x86_64) platform=linux_amd64 ;;
            Darwin-x86_64) platform=osx_amd64 ;;
            Darwin-arm64) platform=osx_arm64 ;;
            MINGW*-x86_64 | MSYS*-x86_64 | CYGWIN*-x86_64) platform=windows_amd64 ;;
            *) echo "FAIL ducklake ($(uname -s)-$(uname -m) is not a platform of TEC-1.5)"; exit 1 ;;
        esac
    fi
    pins="$(awk -v platform="$platform" '$1 !~ /^#/ && $2 == platform { print $1, $3, $4 }' crates/accipiter-executor-duckdb/extensions.pins)"
    if [ -z "$pins" ]; then
        echo "FAIL ducklake (no pin for $platform)"
        exit 1
    fi
    sha256() { if command -v sha256sum > /dev/null; then sha256sum "$1"; else shasum -a 256 "$1"; fi | cut -d ' ' -f 1; }
    mkdir -p "extensions/$platform"
    while read -r name pinned address; do
        target="extensions/$platform/$name.duckdb_extension"
        if [ -f "$target" ] && [ "$(sha256 "$target")" = "$pinned" ]; then
            continue
        fi
        rm -f "$target" "$target.part"
        # Into a file, not a pipe: a second try starts the file again.
        if ! curl --fail --silent --show-error --location --proto '=https' --tlsv1.2 --retry 2 --retry-all-errors --output "$target.gz" "$address" || ! gzip -dc "$target.gz" > "$target.part"; then
            rm -f "$target.part" "$target.gz"
            echo "FAIL ducklake (cannot fetch $address)"
            exit 1
        fi
        rm -f "$target.gz"
        found="$(sha256 "$target.part")"
        if [ "$found" != "$pinned" ]; then
            rm -f "$target.part"
            echo "FAIL ducklake ($name $platform: SHA-256 $found, pinned $pinned)"
            exit 1
        fi
        mv "$target.part" "$target"
    done <<< "$pins"
    echo "ok ducklake"

# The SHA-256 of the decompressed signed extension `file` (such as `sqlite_scanner`) of the
# DuckDB project for `platform`, fetched over https from the extension address of DuckDB v2.0.1,
# the version of the pinned `duckdb` crate, to take its pin in
# `crates/accipiter-executor-duckdb/extensions.pins` (EXD-2.4). It writes nothing.
pin-extension file platform:
    #!/usr/bin/env bash
    set -euo pipefail
    case "{{platform}}" in
        linux_amd64 | osx_amd64 | osx_arm64 | windows_amd64) ;;
        *) echo "FAIL pin-extension ({{platform}} is not a platform of TEC-1.5)"; exit 1 ;;
    esac
    if ! [[ "{{file}}" =~ ^[a-z0-9_]+$ ]]; then
        echo "FAIL pin-extension ({{file}} is not an extension file name)"
        exit 1
    fi
    address="https://extensions.duckdb.org/v2.0.1/{{platform}}/{{file}}.duckdb_extension.gz"
    sha256() { if command -v sha256sum > /dev/null; then sha256sum; else shasum -a 256; fi | cut -d ' ' -f 1; }
    if ! found="$(curl --fail --silent --show-error --location --proto '=https' --tlsv1.2 "$address" | gzip -dc | sha256)"; then
        echo "FAIL pin-extension (cannot fetch $address)"
        exit 1
    fi
    echo "{{file}} {{platform}} $found $address"

# The SHA-256 of the files of the release `version` of `name` (`accipiter` or `ornis`), to take a pin
# (CIN-1.14): it prints the list of sums only once its Sigstore bundle is verified against the
# repository of the publisher, its release workflow and the tag. Needs `gh`. It writes nothing.
pin-release name version:
    @python3 scripts/ci/release_sums.py "{{name}}" "{{version}}"

# Where each pinned SHA-256 comes from (CIN-1.14): the signed list of its release, or a note with
# its source and its day for the closed list of exceptions. Needs `gh` and the network.
pins:
    @{{run}} pins "python3 scripts/ci/check_pins.py"

# Code format (ENG-3.3).
format:
    @{{run}} format "cargo fmt --all --check"

# Lints as errors (ENG-3.2 to ENG-3.5, TEC-1.4), and the workflow checks: actions pinned by full
# hash (CIN-1.3), superseded runs cancelled (CIN-1.4), caches and time limits (CIN-1.8).
lint: ducklake
    @{{run}} lint "cargo clippy --locked --all-targets -- -D warnings" "python3 scripts/ci/check_workflows.py"

# Every crate root forbids unsafe code (ENG-3.1, TEC-1.3).
unsafe:
    @{{run}} unsafe "python3 scripts/ci/check_unsafe.py"

# File size limits (ENG-3.5).
size:
    @{{run}} size "python3 scripts/ci/check_size.py"

# Rust tests, the documentation examples, which every library crate has (CIN-1.12), and the unit
# tests of the checks. The upstream test data is fetched first.
test: ducklake upstream
    @{{run}} test "cargo test --locked --all-targets" "cargo test --locked --doc" "python3 scripts/ci/check_doc_examples.py" "python3 scripts/ci/tests/run_tests.py"

# The line coverage of each crate against its floor in `coverage-floors.toml` (CIN-1.11), measured
# by `cargo-llvm-cov` over the tests of `test`. Needs `cargo-llvm-cov` and the `llvm-tools`
# component of the toolchain. The main process kills a worker that refused to start or was lost, and
# a test kills a replica, while that program may be exiting: a profile written at the exit is then cut
# short, and one unreadable profile fails the merge. In the continuous mode a program keeps its
# profile whole from its start, so killing it breaks nothing and its lines count. A profile that
# cannot be read for another reason still fails.
coverage: ducklake upstream
    @{{run}} coverage "cargo llvm-cov --continuous-mode --locked --workspace --all-targets --json --summary-only --output-path target/coverage.json" "python3 scripts/ci/check_coverage.py target/coverage.json"

# The upstream test data at the pinned commits, in `target/upstream/<project>/<commit>/`
# (TST-3.5): the example manifests of Mergus and the conformance models of Menura. Without
# network access it prints one skip line, or fails when `CI` is set.
upstream:
    @python3 scripts/ci/fetch_upstream.py

# The fidelity of the DuckDB executor (EXD-8): every Menura conformance case with expected rows,
# compiled by the command line of the pinned Menura commit, runs through the worker processes
# and matches. Without the upstream data or a build of Menura it prints one skip line, or fails
# when `CI` is set. CI runs it on every change, so on every change of Menura, of DuckDB or of
# the Rust client (EXD-8.2).
fidelity: ducklake upstream
    @python3 scripts/ci/fidelity_plans.py
    @{{run}} fidelity "cargo test --locked -p accipiter-worker --test fidelity -- --ignored --nocapture"

# The parity requests (TST-2.6): each one through the API door and the MCP door of one replica gives
# the same values, the same fingerprint and the same rejection. `test` runs them too. The first
# command builds the worker, which the replica starts.
parity: ducklake upstream
    @{{run}} parity "cargo build --locked -p accipiter-program -p accipiter-worker" "cargo test --locked -p accipiter-program -p accipiter-worker --test parity"

# The MCP door against the official conformance suite and a client built with an official SDK
# (TST-3.3), through a real replica. Needs Node 22 and the network, for the packages of
# `scripts/mcp_conformance/package-lock.json`.
mcp-conformance: ducklake upstream
    @{{run}} mcp-conformance "python3 scripts/ci/install_mcp_tools.py" "cargo build --locked -p accipiter-program -p accipiter-worker" "cargo test --locked -p accipiter-program -p accipiter-worker --test mcp_conformance -- --ignored"

# Dependency policy and the approved list (TEC-2, TEC-6, OPS-6).
dependencies:
    @{{run}} dependencies "cargo deny --locked check" "python3 scripts/ci/check_approved_dependencies.py"

# Dependency direction between crates (ENG-2.1 to ENG-2.5).
dependency-graph:
    @{{run}} dependency-graph "python3 scripts/ci/check_dependency_graph.py"

# Contract schemas, examples, types and versions (CON-1.1 to CON-1.5, TEC-4). Changed schemas are
# compared with the merge base of `HEAD` and `CONTRACTS_BASE` (default `origin/main`).
contracts: ducklake
    @{{run}} contracts "python3 scripts/check_examples.py" "cargo test --locked -p accipiter-contracts" "python3 scripts/ci/check_contract_versions.py --base {{env_var_or_default("CONTRACTS_BASE", "origin/main")}}"

# The reference implementation of `acc-fp2` reproduces every vector of
# `conformance/golden/fingerprint/` (RCP-3.3b); the Rust tests reproduce the same vectors.
fingerprint-reference:
    @{{run}} fingerprint-reference "python3 scripts/fingerprint_reference.py"

# Structure of the specification: index, examples, template, size, references, coverage, the size
# of a rule (CNV-2.4) and no mark to verify in a delivered rule (CNV-2.5). With `--release`, the
# rules of the workspace version count as delivered too (CIN-4.2).
spec-structure *mode:
    @{{run}} spec-structure "python3 scripts/build_index.py --check" "python3 scripts/check_examples.py" "python3 scripts/ci/check_spec_structure.py {{mode}}"

# Engines, protocols, the clock and randomness stay in their crates (ENG-1.5, ENG-1.6, ENG-4.2).
boundaries:
    @{{run}} boundaries "python3 scripts/ci/check_boundaries.py"

# Every rule of the coverage scope has a case or a test (CFS-4, TST-1.4). In a pull request the
# uncovered rules of the version in progress are listed as pending; `--release` fails on them.
rule-coverage *mode:
    @python3 scripts/ci/check_rule_coverage.py {{mode}}

# The source code emits no error code outside the registry (ERR-1.2).
error-registry:
    @{{run}} error-registry "python3 scripts/ci/check_error_registry.py"

# The conformance suite (CFS-6): every case, or the one whose `id` is given (CFS-6.2). The test
# manifests are checked for provenance first (CFS-2.2). One line per case and a count line; only
# failures print detail. The cases run against a program of this commit with the clock of each case
# (CFS-3.11). Without an `id`, the tests that need that program run first: an expectation put wrong
# on purpose fails, and the released program has no such clock. `just conformance --reversed` runs
# the cases in the opposite order, with the same result (CFS-3.10).
conformance *id: ducklake
    @{{run}} manifest-provenance "python3 scripts/ci/check_manifest_provenance.py"
    @{{run}} conformance-program "python3 scripts/ci/conformance_program.py"
    @{{ if id == "" { run + ' conformance-runner "cargo test --locked -p accipiter-conformance -- --ignored"' } else { "true" } }}
    @cargo run --quiet --locked -p accipiter-conformance -- {{id}}

# The attack-catalog rows and token introspection (IDN-9) against the real Keycloak and Ory
# Hydra (TST-3.2). It runs when both
# containers, `accipiter-keycloak` and `accipiter-hydra`, are running, as the `identity-providers`
# job of CI starts them. Otherwise it prints one skip line, or fails when `CI` is set, since in CI
# the containers are always started. After the check, one `observed` line per real token gives
# its `typ` and the names of its header members and claims, never a value; a failure of that
# report fails the recipe.
identity-providers: ducklake
    #!/usr/bin/env bash
    set -uo pipefail
    running="$(docker inspect --format '{{{{.State.Running}}' accipiter-keycloak accipiter-hydra 2>/dev/null | grep -c '^true$')"
    if [ "$running" != 2 ]; then
        reason="the accipiter-keycloak and accipiter-hydra containers are not running"
        if [ -n "${CI:-}" ]; then
            echo "FAIL identity-providers ($reason)"
            exit 1
        fi
        echo "skip identity-providers ($reason)"
        exit 0
    fi
    tests="cargo test --locked -p accipiter-identity --test identity_providers --test introspection_providers"
    {{run}} identity-providers "$tests -- --ignored --skip tst_3_2"
    status=$?
    if report="$($tests --quiet tst_3_2 -- --ignored --nocapture 2>&1)"; then
        grep '^observed ' <<< "$report"
    else
        echo "FAIL identity-providers (the report of the token shapes)"
        grep -v '^observed ' <<< "$report"
        status=1
    fi
    exit "$status"

# The conditional writes of OPS-2.3, the deletion in the work place (OPS-2.5), the records of
# the audit log (AUD-1.6, decision 0071), the reading of a publication from the Mergus catalog
# (SES-6.2), a session closed on one replica and used on another (SES-7.2, OPS-3.3) and the
# upgrade from 0.10.0 to the branch (ADM-8.3, TST-2.14) against a real
# S3-compatible server (TST-3.6). It runs when the container `accipiter-object-storage` is running, with the
# buckets `accipiter-durable`, `accipiter-work` and `mergus-catalog`, and `accipiter-seals`
# owned by credentials of its own, as the `object-storage` job of CI starts it, and reads the
# address and the credentials of the server from `ACCIPITER_TEST_S3_ENDPOINT`,
# `ACCIPITER_TEST_S3_ACCESS_KEY_ID`, `ACCIPITER_TEST_S3_SECRET_ACCESS_KEY`,
# `ACCIPITER_TEST_S3_SEALS_ACCESS_KEY_ID` and `ACCIPITER_TEST_S3_SEALS_SECRET_ACCESS_KEY`. The
# upgrade test runs the binaries of 0.10.0 in `ACCIPITER_TEST_PREVIOUS_RELEASE`, which
# `scripts/ci/fetch_previous_release.py` fetches in CI; without them it skips, or fails when
# `CI` is set. Without the container the recipe prints one skip line, or fails when `CI` is
# set, since in CI the container is always started. Every command names the same three packages, so
# that cargo compiles one graph and DuckDB once; the first builds the worker, which the tests of
# `accipiter-program` start.
object-storage: ducklake upstream
    #!/usr/bin/env bash
    set -uo pipefail
    running="$(docker inspect --format '{{{{.State.Running}}' accipiter-object-storage 2>/dev/null)"
    if [ "$running" != true ]; then
        reason="the accipiter-object-storage container is not running"
        if [ -n "${CI:-}" ]; then
            echo "FAIL object-storage ($reason)"
            exit 1
        fi
        echo "skip object-storage ($reason)"
        exit 0
    fi
    packages="-p accipiter-storage -p accipiter-program -p accipiter-worker"
    {{run}} object-storage "cargo build --locked $packages" "cargo test --locked $packages --test object_storage --test audit_object_storage --test mergus_object_storage --test model_registry_object_storage --test closed_sessions_object_storage --test compatibility_object_storage -- --ignored" "cargo test --locked $packages --bin accipiter consistency_tests -- --ignored"

# The load test (TST-2.10a): the release programs answer generated users and requests, first in the
# lane `screen` alone and then with the lane `agents` full. It fails on what the rules forbid, never
# on a time, and leaves its report in `target/load/report.json`. The programs are built by
# themselves, as a release builds them, before the crate that writes the generated data.
load: ducklake upstream
    #!/usr/bin/env bash
    set -uo pipefail
    rm -rf target/load
    example="$(ls -t "$PWD"/target/upstream/mergus/*/schemas/mergus_manifest/v1/valid/with_pii.json | head -n 1)"
    {{run}} load "cargo build --release --locked -p accipiter-program -p accipiter-worker" "cargo run --release --locked -p accipiter-benchmarks -- load $PWD/target/release/accipiter $example target/load"
    status=$?
    if [ "$status" = 0 ]; then
        python3 -m json.tool target/load/report.json
    fi
    exit "$status"

# The injected failures (TST-2.11): one part of a loaded replica stops at a time, and it reacts as
# the rule of that part states. Each failure takes from seconds to a minute, so CI runs them every
# night (CIN-1.2, CIN-2.3) and not with `test`.
chaos: ducklake upstream
    @{{run}} chaos "cargo build --locked --all-targets" "cargo test --locked --test chaos -- --ignored --test-threads=1"

# The advisories of the RustSec database that affect a dependency of `Cargo.lock` (CIN-2.1). It
# fetches the database, and leaves what it finds in `target/advisories/report.json`.
advisories:
    @{{run}} advisories "python3 scripts/ci/advisories.py target/advisories/report.json"

# The tags of the neighbors that no issue names yet (CIN-2.5), in `target/upstream-watch/report.json`.
# It reads the issues with the token of `GITHUB_TOKEN`, from the repository of `GITHUB_REPOSITORY`.
upstream-watch:
    @{{run}} upstream-watch "python3 scripts/ci/upstream_watch.py target/upstream-watch/report.json"

# The garbage requests (TST-2.13): every target for ten minutes, or those named in `arguments`, such
# as `just fuzz --seconds 60 access_token`. It needs `cargo-fuzz` 0.13.2, as `fuzz.yml` pins it, and
# Linux x86-64; `fuzz/rust-toolchain.toml` pins the nightly compiler (TEC-5.3).
fuzz *arguments: upstream
    @python3 scripts/ci/fuzz.py {{arguments}}

# The mutation score of one core crate (CIN-2.6), in `target/mutants/<crate>.json`, or, without a
# crate, the report that joins the scores measured before. It needs `cargo-mutants` 27.1.0, as
# `mutants.yml` pins it, takes hours, and changes the files of `crates/` while it runs.
mutants crate="": ducklake upstream
    @python3 scripts/ci/mutants.py {{ if crate == "" { "report" } else { "run " + crate } }}

# The traceability table of the version in progress, in `target/traceability.md`, never
# committed (TST-1.4, CFS-6.3).
traceability:
    @python3 scripts/ci/check_rule_coverage.py --traceability target/traceability.md

# The programs of one platform of a release, on a machine of that platform, in
# `target/builds/<platform>/` (CIN-4.3 step 2). On Linux it needs Docker.
release-build platform: ducklake
    python3 scripts/release/build.py "{{platform}}" "target/builds/{{platform}}"

# The files of a release from the programs of the four platforms in `target/builds/`, checked with
# `ornis-delivery` and started (CIN-4.9). It signs and publishes nothing. Needs Docker, `objdump`,
# `cargo-cyclonedx` 0.5.10, as `release.yml` pins it, and `scripts/ci/requirements.txt`.
release-dry-run:
    #!/usr/bin/env bash
    set -euo pipefail
    rm -rf target/attached target/release-files
    mkdir -p target/attached
    python3 scripts/ci/check_rule_coverage.py --traceability target/attached/traceability.md > /dev/null
    python3 scripts/release/assemble.py --builds target/builds --attached target/attached --output target/release-files
    (cd target/release-files && sha256sum -- *)
    python3 scripts/release/delivery_check.py --files target/release-files --report target/delivery-report.json --dry-run
    python3 scripts/release/start_check.py --files target/release-files

# The API description against the route table of the code, its examples and the compatibility of
# `/v1` with the base branch (API-8.2, API-1.2, TEC-5.2). Needs `scripts/ci/requirements.txt`.
openapi base="origin/main":
    @{{run}} openapi "python3 scripts/ci/check_openapi.py {{base}}" "python3 scripts/ci/tests/run_tests.py openapi_test*.py"
