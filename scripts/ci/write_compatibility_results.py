"""Write the results file of a `ci` run, from which a release builds its matrix (CIN-5.1, CIN-5.2).

Usage: write_compatibility_results.py --run <run id> --commit <sha> --counts <directory>
                                      --output <results.json>

The file has the format that `build_compatibility_matrix.py` documents:

- `checks`: the conclusion of every job of the run, by its job name, except this script's own
  job, `compatibility-results`, which is still running. The run is the release workflow, which
  calls `ci.yml` on the tag commit (CIN-4.3, CIN-5.1): GitHub names a job of a called workflow
  `<calling job> / <job>`, and the name of the job is read after the last ` / `. The release
  calls `ci.yml` twice, so each job appears twice. In the part that does not run it, a job with a
  job-level `if:` ends as skipped, and a matrix job, whose steps alone are skipped, as `success`:
  so a job keeps the conclusion of a part where it did not pass, and `success` before `skipped`.
- `rows`: one row per platform of TEC-1.5 on which the run executes the test suite (CIN-5.3).
  Linux x86-64 runs it in the job `test` and depends on the checks `test`, `fidelity`,
  `identity-providers` and `contracts` that are in the run; every other platform runs it in, and
  depends on, its job `platforms (<platform>)`.

Every version comes from the repository, never typed here: Accipiter from `Cargo.toml`; Menura and
DuckDB from `Cargo.lock`; the Mergus manifest contract from the schema Accipiter validates against;
Keycloak and Hydra from the images that `ci.yml` pins. The tests passed and the total of a
platform come from `<counts>/<platform>.json`, written by `count_tests.py`; a platform without one
has no counts. Fields with no value in 0.3.x are left out; the builder writes them `n/a`.

The jobs come from the GitHub REST API, read with the automatic token (`actions: read`). Results
are written even when checks failed, so that the builder reports CIN-5.4 itself.
"""
import json
import pathlib
import re
import sys

import github_api
import workspace

OWN_JOB = "compatibility-results"
CALLED_SEPARATOR = " / "
SKIPPED = "skipped"
SUCCESS = "success"
LINUX = "linux-x86-64"
PLATFORMS = (LINUX, "macos-x86-64", "macos-arm64", "windows-x86-64")
LINUX_TEST_JOB = "test"
LINUX_CHECKS = (LINUX_TEST_JOB, "fidelity", "identity-providers", "contracts")
ENGINE = "duckdb"
ENGINE_CRATE = "duckdb"
MENURA_CRATE = "menura-core"
JOBS_PER_PAGE = 100
MANIFEST_SCHEMA = ("crates", "accipiter-session", "src", "catalog", "schema.rs")
MANIFEST_CONTRACT_VERSION = re.compile(r'required\("contract_version", Node::Exactly\((\d+)\)\)')
PROVIDER_WORKFLOW = (".github", "workflows", "ci.yml")
# The image of each identity provider in `ci.yml`, as `<variable>: <image>:<tag>@<digest>`.
PROVIDER_IMAGES = (("Keycloak", "KEYCLOAK_IMAGE"), ("Hydra", "HYDRA_IMAGE"))
# The `duckdb` crate encodes the DuckDB version as `1.<major><minor:02><patch:02>.<crate patch>`.
ENCODED_ENGINE_VERSION = re.compile(r"^1\.(\d{5,})\.\d+$")
USAGE = (
    "usage: write_compatibility_results.py --run <run id> --commit <sha> --counts <directory>"
    " --output <results.json>"
)


class ResultsError(Exception):
    """A version that cannot be read from the repository."""


def engine_version(crate_version):
    """Return the DuckDB version that a `duckdb` crate version encodes."""
    encoded = ENCODED_ENGINE_VERSION.match(crate_version)
    if not encoded:
        raise ResultsError(f"the duckdb crate version {crate_version} encodes no DuckDB version")
    number = int(encoded.group(1))
    return f"{number // 10000}.{number // 100 % 100}.{number % 100}"


def locked_version(root, crate):
    """Return the version of a package of `Cargo.lock`."""
    lock = workspace.read_toml(root / "Cargo.lock")
    versions = {package["version"] for package in lock.get("package", []) if package["name"] == crate}
    if len(versions) != 1:
        raise ResultsError(f"Cargo.lock does not hold exactly one version of {crate}")
    return versions.pop()


def manifest_contract_version(root):
    """Return the Mergus manifest contract version that Accipiter validates against."""
    found = MANIFEST_CONTRACT_VERSION.findall(root.joinpath(*MANIFEST_SCHEMA).read_text("utf-8"))
    if len(found) != 1:
        raise ResultsError("the Mergus manifest schema pins no single contract version")
    return found[0]


def identity_providers(root):
    """Return the identity providers and the versions of the images that CI runs."""
    text = root.joinpath(*PROVIDER_WORKFLOW).read_text("utf-8")
    providers = []
    for name, variable in PROVIDER_IMAGES:
        image = re.search(rf"^\s*{variable}:\s*\S+:v?(?P<version>[0-9][^@\s]*)@", text, re.MULTILINE)
        if not image:
            raise ResultsError(f"ci.yml pins no version in {variable}")
        providers.append({"name": name, "version": image.group("version")})
    return providers


def job_name(name):
    """Return the name of a job without the name of the job that called its workflow."""
    return name.rsplit(CALLED_SEPARATOR, 1)[-1]


def fetch_checks(run_id, fetch_json):
    """Return the conclusion of every job of the run, by job name, following the pages."""
    jobs, page = [], 1
    while True:
        document = fetch_json(f"actions/runs/{run_id}/jobs?per_page={JOBS_PER_PAGE}&page={page}")
        batch = document.get("jobs", [])
        jobs.extend(batch)
        if len(batch) < JOBS_PER_PAGE or len(jobs) >= document.get("total_count", 0):
            break
        page += 1
    checks = {}
    for job in jobs:
        name = job_name(job["name"])
        conclusion = job.get("conclusion") or job.get("status", "unknown")
        if name != OWN_JOB and checks.get(name, SKIPPED) in (SKIPPED, SUCCESS) and (
            name not in checks or conclusion != SKIPPED
        ):
            checks[name] = conclusion
    return checks


def platform_checks(platform, checks):
    """Return the checks the row of a platform depends on, or [] if its tests did not run."""
    if platform == LINUX:
        if LINUX_TEST_JOB not in checks:
            return []
        return [name for name in LINUX_CHECKS if name in checks]
    job = f"platforms ({platform})"
    return [job] if job in checks else []


def platform_counts(directory, platform):
    """Return the counts of a platform's test run, or {} when it wrote none."""
    path = pathlib.Path(directory) / f"{platform}.json"
    if not path.is_file():
        return {}
    document = json.loads(path.read_text(encoding="utf-8"))
    return {key: document[key] for key in ("tests_passed", "tests_total")}


def results(root, commit, checks, counts_directory):
    """Return the results document of a run."""
    versions = {
        "menura_version": locked_version(root, MENURA_CRATE),
        "engine": ENGINE,
        "engine_version": engine_version(locked_version(root, ENGINE_CRATE)),
        "manifest_contract_version": manifest_contract_version(root),
        "identity_providers": identity_providers(root),
    }
    rows = [
        {"platform": platform, "checks": depends_on, **versions,
         **platform_counts(counts_directory, platform)}
        for platform in PLATFORMS
        if (depends_on := platform_checks(platform, checks))
    ]
    version = workspace.read_toml(root / "Cargo.toml")["workspace"]["package"]["version"]
    return {"accipiter_version": version, "commit": commit, "checks": checks, "rows": rows}


def main(arguments, fetch_json=github_api.fetch_json, root=workspace.REPOSITORY_ROOT):
    """Entry point: print one line; return 1 if the results cannot be written."""
    if len(arguments) != 8 or arguments[0::2] != ["--run", "--commit", "--counts", "--output"]:
        print(USAGE, file=sys.stderr)
        return 2
    run_id, commit, counts_directory, output = arguments[1::2]
    try:
        document = results(root, commit, fetch_checks(run_id, fetch_json), counts_directory)
    except (github_api.ApiError, ResultsError, OSError, ValueError, KeyError) as error:
        print(f"FAIL compatibility-results\n{type(error).__name__}: {error}")
        return 1
    text = json.dumps(document, indent=2, ensure_ascii=False) + "\n"
    pathlib.Path(output).write_text(text, encoding="utf-8")
    print("ok compatibility-results")
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
