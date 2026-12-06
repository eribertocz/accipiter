"""Compile the plans of the fidelity test of the DuckDB executor (EXD-8.1).

The cases are the Menura conformance cases at the commit Accipiter pins whose `expect.outcome`
is `plan` or `runtime_error` and that carry `expect.rows`, with the models and data of
`conformance/models/` (Menura CS-1, CS-2). They are read from the fetched checkout of
`fetch_upstream.py` (TST-3.5), never copied into Accipiter. Each query is compiled by the public
command line of that same Menura commit, `menura compile`, built from the fetched sources.

The output goes to `target/upstream/fidelity/<commit>/`: one `<case id>.plan.json` per case
that compiles, and `cases.json`, the list of the cases with the paths the test reads and, for a
case whose query does not compile, the code of the compile error. Nothing here runs a query:
the test `fidelity` of `accipiter-worker` does, through the complete executor.

Without the fetched checkout, or when Menura cannot be built, it prints one `skip` line and
exits 0, or fails when `CI` is set.
"""
import json
import os
import pathlib
import subprocess
import sys
import tempfile

import fetch_upstream
import workspace

PROJECT = "menura"
OUTCOMES = ("plan", "runtime_error")


def checkout(root):
    """Return the fetched Menura checkout at the pinned commit, and the commit."""
    _, commit = fetch_upstream.PROJECTS[PROJECT]
    return fetch_upstream.destination(root, PROJECT, commit), commit


def build_menura(root, source):
    """Build the `menura` command line of `source`; return its path, or None on failure."""
    target = root / "target" / "upstream" / "menura-build"
    completed = subprocess.run(
        ["cargo", "build", "--quiet", "--locked", "--release", "-p", "menura-cli"],
        cwd=source,
        env={**os.environ, "CARGO_TARGET_DIR": str(target)},
        stdout=subprocess.PIPE,
        stderr=subprocess.STDOUT,
        text=True,
        check=False,
    )
    program = target / "release" / ("menura.exe" if os.name == "nt" else "menura")
    return program if completed.returncode == 0 and program.is_file() else None


def selected_cases(source):
    """Return `(path, case)` for every case of EXD-8.1, ordered by path."""
    import yaml  # pylint: disable=import-outside-toplevel

    cases = []
    for path in sorted((source / "conformance" / "cases").rglob("*.yaml")):
        case = yaml.safe_load(path.read_text(encoding="utf-8"))
        expect = case.get("expect") or {}
        if expect.get("outcome") in OUTCOMES and "rows" in expect:
            cases.append((path, case))
    return cases


def compile_arguments(program, model, case, scratch):
    """Return the arguments of `menura compile` for `case` of the model folder `model`."""
    query = scratch / "query.json"
    query.write_text(json.dumps(case["query"]), encoding="utf-8")
    arguments = [
        str(program), "compile",
        "--model", str(model / "model.yaml"),
        "--catalog-schema", str(model / "catalog-schema.json"),
        "--query", str(query),
        "--security-context", str(model / "contexts" / case["security_context"]),
    ]
    if (model / "catalog-state.json").is_file():
        arguments += ["--catalog-state", str(model / "catalog-state.json")]
    for option, key in (("--load-options", "load_options"), ("--compile-options", "compile_options")):
        if key in case:
            options = scratch / f"{key}.json"
            options.write_text(json.dumps(case[key]), encoding="utf-8")
            arguments += [option, str(options)]
    return arguments


def compile_case(program, source, path, case, output, scratch):
    """Compile one case; return its entry of `cases.json`."""
    model = source / "conformance" / "models" / case["model"]
    expect = case["expect"]
    entry = {
        "id": case["id"],
        "model": str(model),
        "rows": str(path.parent / expect["rows"]),
        "row_order": expect.get("row_order", "exact"),
        # YAML 1.1 reads `1e-12` as a string, so the tolerance is read as a number here.
        "tolerance": None if expect.get("tolerance") is None else float(expect["tolerance"]),
    }
    completed = subprocess.run(
        compile_arguments(program, model, case, scratch),
        stdout=subprocess.PIPE,
        stderr=subprocess.PIPE,
        text=True,
        check=False,
    )
    document = json.loads(completed.stdout) if completed.stdout.strip() else {}
    if completed.returncode == 0 and document.get("contract") == "menura.compiled_plan":
        plan = output / f"{case['id']}.plan.json"
        plan.write_text(completed.stdout, encoding="utf-8")
        entry["plan"] = str(plan)
    else:
        diagnostics = document.get("diagnostics") or [{}]
        entry["compile_error"] = diagnostics[0].get("code", "the command failed")
    return entry


def skip_or_fail(reason):
    """Print why nothing was compiled; return the exit status."""
    if os.environ.get("CI"):
        print(f"FAIL fidelity-plans ({reason})")
        return 1
    print(f"skip fidelity-plans ({reason})")
    return 0


def main(arguments):
    """Entry point: compile every case of EXD-8.1."""
    root = workspace.root_from_arguments(arguments)
    source, commit = checkout(root)
    if fetch_upstream.fetched_commit(source) != commit:
        return skip_or_fail("the Menura checkout is not fetched")
    program = build_menura(root, source)
    if program is None:
        return skip_or_fail("Menura cannot be built")
    output = root / "target" / "upstream" / "fidelity" / commit
    output.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory() as scratch:
        entries = [
            compile_case(program, source, path, case, output, pathlib.Path(scratch))
            for path, case in selected_cases(source)
        ]
    (output / "cases.json").write_text(json.dumps(entries, indent=2) + "\n", encoding="utf-8")
    compiled = sum(1 for entry in entries if "plan" in entry)
    print(f"ok fidelity-plans ({compiled} of {len(entries)} cases compiled)")
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
