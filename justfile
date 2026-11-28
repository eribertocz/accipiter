# Repository tasks. Each check prints one line, `ok <name>` or `FAIL <name>`, and only a
# failure prints its detail (FLU-13.5).

run := "python3 scripts/ci/run.py"

# Run every check, in order, and fail if any of them fails.
check:
    #!/usr/bin/env bash
    status=0
    for name in format lint unsafe size test dependencies dependency-graph contracts spec-structure openapi; do
        just "$name" || status=1
    done
    exit "$status"

# Code format (ENG-3.3).
format:
    @{{run}} format "cargo fmt --all --check"

# Lints as errors (ENG-3.2 to ENG-3.5, TEC-1.4), and actions pinned by full hash (CIN-1.3).
lint:
    @{{run}} lint "cargo clippy --locked --all-targets -- -D warnings" "python3 scripts/ci/check_workflows.py"

# Every crate root forbids unsafe code (ENG-3.1, TEC-1.3).
unsafe:
    @{{run}} unsafe "python3 scripts/ci/check_unsafe.py"

# File size limits (ENG-3.5).
size:
    @{{run}} size "python3 scripts/ci/check_size.py"

# Rust tests and the unit tests of the checks.
test:
    @{{run}} test "cargo test --locked --all-targets" "python3 scripts/ci/tests/run_tests.py"

# Dependency policy and the approved list (TEC-2, TEC-6, OPS-6).
dependencies:
    @{{run}} dependencies "cargo deny --locked check" "python3 scripts/ci/check_approved_dependencies.py"

# Dependency direction between crates (ENG-2.1 to ENG-2.5).
dependency-graph:
    @{{run}} dependency-graph "python3 scripts/ci/check_dependency_graph.py"

# Contract schemas, examples, types and versions (CON-1.1 to CON-1.5, TEC-4). Changed schemas are
# compared with the merge base of `HEAD` and `CONTRACTS_BASE` (default `origin/main`).
contracts:
    @{{run}} contracts "python3 scripts/check_examples.py" "cargo test --locked -p accipiter-contracts" "python3 scripts/ci/check_contract_versions.py --base {{env_var_or_default("CONTRACTS_BASE", "origin/main")}}"

# Structure of the specification: index, examples, template, size, references, coverage (CNV).
spec-structure:
    @{{run}} spec-structure "python3 scripts/build_index.py --check" "python3 scripts/check_examples.py" "python3 scripts/ci/check_spec_structure.py"

# The API description against the route table of the code, its examples and the compatibility of
# `/v1` with the base branch (API-8.2, API-1.2, TEC-5.2). Needs `scripts/ci/requirements.txt`.
openapi base="origin/main":
    @{{run}} openapi "python3 scripts/ci/check_openapi.py {{base}}" "python3 scripts/ci/tests/run_tests.py openapi_test*.py"
