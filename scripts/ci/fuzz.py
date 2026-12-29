"""Run the targets of garbage requests (TST-2.13) with `cargo-fuzz` and keep what they find (CIN-2.2).

Usage: fuzz.py [--seconds <number>] [<target> ...]. Without a target it runs all of them, each for
ten minutes, at once when the machine has a processor for each. It needs the nightly compiler that
`fuzz/rust-toolchain.toml` pins.

Each target starts from the invented seeds of `fuzz/corpus/<target>/`, which a run never changes,
and goes on after a finding, so that a known one hides no other. A finding is a crash, a time-out,
too much memory or an answer that TST-2.13 forbids; findings with the same cause are one. The
findings go to `target/fuzz/findings.json`, in the form that `open_findings.py` reads.

An input is published, in base64, only when it shows no weakness of security. It is withheld when
both are true:

- someone outside the company can send it: the target takes bytes from the network (`TARGETS`);
- it stops or holds the program: anything but a forbidden answer, which harms only who asked for it.

A kind of failure that is not known is withheld too. This program then says only that the target
failed, in the finding and in the log, which anyone can read. The log of a target is never printed.
On the machine of a person, where `CI` is not set, the withheld input is kept and its path printed.
"""
import argparse
import base64
import concurrent.futures
import json
import os
import pathlib
import re
import shutil
import subprocess
import sys
from typing import NamedTuple

import fetch_upstream
import workspace

FUZZ = workspace.REPOSITORY_ROOT / "fuzz"
OUTPUT = workspace.REPOSITORY_ROOT / "target" / "fuzz"
BUILD = OUTPUT / "build"
PROGRAMS = BUILD / "x86_64-unknown-linux-gnu" / "release"
# Whether each target takes bytes that someone outside the company can send. The manifest does not:
# it comes from the storage of the company, written by its own Mergus.
TARGETS = {
    "api_request": True,
    "mcp_request": True,
    "access_token": True,
    "session_ticket": True,
    "mergus_manifest": False,
}
SECONDS = 600
SECONDS_OF_AN_INPUT = 10
SECONDS_TO_REDUCE = 60
LARGEST_INPUT = 8192
FORBIDDEN = re.compile(r"^TST-2\.13 forbids: (?P<answer>[^\n]+)$", re.MULTILINE)
PANIC = re.compile(r"panicked at (?P<place>[^\s:]+:\d+):\d+")
ANSWER, CRASH, TIME_OUT, MEMORY = "answer", "crash", "time-out", "memory"


class Failure(NamedTuple):
    """Why a target stopped: a kind, and what tells it from another failure of that kind."""

    kind: str
    cause: str


def failure_of(output):
    """Return the failure that the output of a target states, or None when it did not stop."""
    forbidden = FORBIDDEN.search(output)
    if forbidden:
        return Failure(ANSWER, forbidden.group("answer"))
    if "ERROR: libFuzzer: timeout" in output:
        return Failure(TIME_OUT, f"an input takes over {SECONDS_OF_AN_INPUT} seconds")
    if "ERROR: libFuzzer: out-of-memory" in output:
        return Failure(MEMORY, "an input takes too much memory")
    if "ERROR: " in output:
        place = PANIC.search(output)
        return Failure(CRASH, f"a crash at {place.group('place')}" if place else "a crash")
    return None


def is_published(target, failure):
    """Return whether the input of a failure shows no weakness of security."""
    return failure.kind == ANSWER or not TARGETS.get(target, True)


def finding_of(target, failure, content):
    """Return the finding of one failure, with its input only when it is published."""
    if not is_published(target, failure):
        return {
            "finding": f"the target `{target}` failed, and its input is not published",
            "detail": f"The target is `{target}`.",
        }
    encoded = base64.b64encode(content).decode("ascii")
    return {
        "finding": f"the target `{target}`: {failure.cause}",
        "detail": f"The smallest input that reproduces it, in base64: `{encoded}`",
    }


def execute(target, *arguments):
    """Run the program of a target; return its output, which the caller never prints."""
    completed = subprocess.run(
        [str(PROGRAMS / target), *arguments],
        stdout=subprocess.PIPE,
        stderr=subprocess.STDOUT,
        check=False,
    )
    return completed.stdout.decode("utf-8", errors="replace")


def limits(seconds):
    """Return the arguments that limit a run and each of its inputs."""
    return [f"-max_total_time={seconds}", f"-timeout={SECONDS_OF_AN_INPUT}"]


def reproduce(target, file, run=execute):
    """Return the failure of one input, or None."""
    return failure_of(run(target, f"-timeout={SECONDS_OF_AN_INPUT}", str(file)))


def smallest_of_each(target, files, run=execute):
    """Return `{failure: file}` with the smallest file of each failure."""
    smallest = {}
    for file in sorted(files, key=lambda path: (path.stat().st_size, path.name)):
        failure = reproduce(target, file, run)
        if failure is not None:
            smallest.setdefault(failure, file)
    return smallest


def reduced(target, failure, file, run=execute):
    """Return the content of the smallest input known with the failure of `file`."""
    smaller = file.with_name(f"reduced-{file.name}")
    run(target, "-minimize_crash=1", *limits(SECONDS_TO_REDUCE),
        f"-exact_artifact_path={smaller}", str(file))
    if smaller.is_file() and reproduce(target, smaller, run) == failure:
        return min(smaller.read_bytes(), file.read_bytes(), key=len)
    return file.read_bytes()


def seeds(target):
    """Return the folders with the seeds of a target. The manifests are the examples that Mergus
    publishes, fetched and never kept here (TST-3.5)."""
    folders = [FUZZ / "corpus" / target]
    if target == "mergus_manifest":
        _, commit = fetch_upstream.PROJECTS["mergus"]
        examples = fetch_upstream.destination(workspace.REPOSITORY_ROOT, "mergus", commit)
        folders += [examples / "schemas/mergus_manifest/v1" / name for name in ("valid", "invalid")]
    return [str(folder) for folder in folders if folder.is_dir()]


def empty_folder(path):
    """Return `path` as an empty folder."""
    shutil.rmtree(path, ignore_errors=True)
    path.mkdir(parents=True)
    return path


def run_target(target, seconds, run=execute, output=OUTPUT):
    """Run one target for `seconds`; return its findings."""
    found, corpus = empty_folder(output / "found" / target), empty_folder(output / "corpus" / target)
    said = run(
        target, str(corpus), *seeds(target), *limits(seconds), f"-max_len={LARGEST_INPUT}",
        "-fork=1", "-ignore_crashes=1", "-ignore_timeouts=1", "-ignore_ooms=1",
        f"-artifact_prefix={found}/",
    )
    findings = []
    for failure, file in smallest_of_each(target, list(found.iterdir()), run).items():
        finding = finding_of(target, failure, reduced(target, failure, file, run))
        if not is_published(target, failure) and not os.environ.get("CI"):
            print(f"withheld: {file}")
        if finding not in findings:
            findings.append(finding)
    # A target that never started, or whose failures do not repeat, must not pass for a clean one.
    if not findings and ("INFO: exiting: 0 " not in said or any(found.iterdir())):
        findings.append({"finding": f"the target `{target}` did not reach its end",
                         "detail": "It stopped, and no input that it kept repeats it."})
    return findings


def build():
    """Build every target; return whether it worked. Its output holds no input: it is printed."""
    for command in (["cargo", "test", "--quiet", "--lib", "--target-dir", str(OUTPUT / "tests")],
                    ["cargo", "fuzz", "build", "--fuzz-dir", ".", "--target-dir", str(BUILD)]):
        completed = subprocess.run(command, cwd=FUZZ, text=True, check=False,
                                   stdout=subprocess.PIPE, stderr=subprocess.STDOUT)
        if completed.returncode != 0:
            print(f"FAIL fuzz\n{completed.stdout.rstrip()}")
            return False
    return True


def main(arguments):
    """Entry point: run the targets, keep the findings and return 1 if there is any."""
    parser = argparse.ArgumentParser()
    parser.add_argument("--seconds", type=int, default=SECONDS)
    parser.add_argument("targets", nargs="*", metavar="target")
    options = parser.parse_args(arguments)
    unknown = sorted(set(options.targets) - set(TARGETS))
    if unknown:
        parser.error(f"no target is named {', '.join(unknown)}; there are {', '.join(TARGETS)}")
    report = OUTPUT / "findings.json"
    report.unlink(missing_ok=True)
    if not build():
        return 1
    targets, findings = options.targets or list(TARGETS), []
    with concurrent.futures.ThreadPoolExecutor(os.cpu_count()) as pool:
        results = list(pool.map(lambda target: run_target(target, options.seconds), targets))
    for target, found in zip(targets, results):
        print(f"FAIL fuzz {target}" if found else f"ok fuzz {target}", flush=True)
        for finding in found:
            print(f"{finding['finding']}\n{finding['detail']}", flush=True)
        findings += found
    report.write_text(json.dumps({"findings": findings}), encoding="utf-8")
    return 1 if findings else 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
