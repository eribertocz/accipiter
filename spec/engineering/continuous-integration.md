# Continuous integration and release

## Purpose

Every check CI runs, what it enforces and whether it blocks; and how a version is released.
CI runs on GitHub Actions: on every push to a pull request branch, on every merge to `main`, and
on a schedule. Branch protection makes the blocking checks required.

## Depends on

[`standards.md`](standards.md), [`technology.md`](technology.md), [`testing.md`](testing.md), [`conformance-suite.md`](conformance-suite.md), [`development-workflow.md`](development-workflow.md), [`../roadmap.md`](../roadmap.md) (RDM-3, RDM-5), [`../behavior/admin/delivery.md`](../behavior/admin/delivery.md) (ADM-10).

## CIN-1 On every pull request and every push to `main`

| Check | What it does | Enforces | Blocks |
|---|---|---|---|
| `format` | `cargo fmt --check` | ENG-3.3 | Yes |
| `lint` | `clippy` with `pedantic`, `unwrap_used`, `expect_used`, `panic`, `missing_docs` and `too_many_lines` as errors | ENG-3.2 to ENG-3.5, ENG-3.7 | Yes |
| `unsafe` | Every crate has `#![forbid(unsafe_code)]` | ENG-3.1 | Yes |
| `size` | No code file exceeds 400 lines without a registered exception, nor 600 in any case | ENG-3.5 | Yes |
| `test` | `cargo test --locked --all-targets`, then the documentation examples (`cargo test --locked --doc`) | ENG-5, CIN-1.12 | Yes |
| `coverage` | Line coverage of each crate against its floor | CIN-1.11 | Yes, from 0.6.0 |
| `dependencies` | `cargo deny check`: approved list, licenses, sources, advisories; one cryptographic library | TEC-2, TEC-3.1, TEC-6 | Yes |
| `dependency-graph` | Graph test: direction of ENG-2, no cycles, doors only on the core, Menura in one crate | ENG-2 | Yes |
| `boundaries` | No crate outside the executors names an engine; none outside its door names a protocol; nobody reads the time or generates randomness outside the interfaces; the ClickHouse executor does not use `bind()` | ENG-1.5, ENG-1.6, ENG-4.2, EXC-3.2 | Yes |
| `conformance` | The Accipiter conformance suite, against the real infrastructure of TST-3 | TST-1, RDM-3 | Yes |
| `security` | Attack catalog, isolation and silence tests | TST-2.3 to TST-2.5 | Yes |
| `fidelity` | The Menura conformance suite through the executors | EXD-8, EXC-7.2 | Yes |
| `parity` | Same values, fingerprint and rejection through the doors that exist | TST-2.6 | Yes, from 0.10.0 |
| `mcp-conformance` | The official MCP server conformance suite | TST-3.3, TEC-3.3 | Yes, from 0.10.0 |
| `platforms` | On macOS x86-64, macOS ARM64 and Windows x86-64: build, unit tests and the part of the suite that needs no external server; result fingerprints equal those of Linux | TEC-1.5, TEC-1.6 | Yes |
| `rule-coverage` | Every rule of the version's scope has a test that cites it, and every test cites an existing rule | TST-1.4, RDM-3.2 | Yes |
| `contracts` | Every schema is valid; every example validates; a changed schema bumps its version | CON-1 | Yes |
| `openapi` | Every route of the code is in `openapi.yaml` and the reverse; no change breaks `/v1` | API-8.2 | Yes |
| `spec-structure` | Index and generated references up to date; template and size of every specification file; every rule reference exists; every rule in exactly one version | README | Yes |
| `error-registry` | The code emits no error code outside the registry | ERR-1.2 | Yes |
| `benchmarks` | Measurements by instruction count; more than 10 % above the baseline fails | ENG-7.3 | Yes, from 0.15.0; before, it reports |
| `scope` | Branch name against the files changed | FLU-3.3, FLU-5.3 | Yes |
| `co-author` | Every commit by an agent carries `Co-Authored-By` | FLU-5.4 | Yes |
| `issue-label` | The linked issue has exactly one of `spec` or `impl` | FLU-5.5 | Yes |
| `language` | Titles, bodies and commits that are not in English | FLU-10 | No (warns) |

- **CIN-1.1.** Checks that need real servers (identity providers, ClickHouse, object storage) run on Linux x86-64, with those servers in containers of pinned versions. The other platforms run what needs none (`platforms`).
- **CIN-1.2.** CI of a pull request ends in under 15 minutes **[Default]**. What does not fit (long garbage-request runs, full injected failures, coexistence of versions) runs on a schedule (CIN-2).
- **CIN-1.3.** Workflows use only actions pinned by commit hash, not by tag, and with the least permissions.
- **CIN-1.4.** **Superseded runs.** Every workflow that runs on pull requests cancels the run still in progress for the same pull request and workflow when a newer commit is pushed to it: only the run of the head commit decides. On `main`, a run that has started is never cancelled: one run per workflow runs and only the newest push waits, so a newer push cancels the older waiting run. Runs on tags and on a schedule are never cancelled. These rules follow the shared runner pool of the platform (eribertocz/ornis#35).
- **CIN-1.5.** **Changes of the specification alone.** When every file a pull request changes is in the specification scope (FLU-5.6) and none is read by code, the checks that build or test code end as skipped instead of running: `format`, `lint`, `unsafe`, `size`, `test`, `dependencies`, `dependency-graph`, `boundaries`, `conformance`, `security`, `fidelity`, `parity`, `mcp-conformance`, `platforms`, `openapi`, `error-registry` and `benchmarks`. The other checks of the table always run. The decision is a first job of each workflow, so every required check still reports a result; a path filter on a whole workflow, which leaves a required check waiting for ever, is not used. Pushes to `main`, scheduled runs and the release workflow run every check (CIN-1.13).
- **CIN-1.6.** **Specification files that code reads.** `.github/code-reads-spec.txt` lists the files and directories under `spec/` that code, tests or check programs outside the specification scope read, one entry per line with the syntax of `.github/specification-scope.txt`. An entry MAY be followed, on the same line, by the names of the checks that read it (`spec/INDEX.md conformance`); an entry without names is read by every check. A pull request that changes one of them runs the checks that read it, and the code checks of CIN-1.5 that no changed file needs end as skipped; a pull request that changes an entry without names runs every check (CIN-1.5). A push to `main` still runs every check (CIN-1.13), so a reader missing from a line is found there at once. A test fails when code names a path under `spec/` that the list does not cover, so a new reader cannot be forgotten.
- **CIN-1.7.** **The full matrix after the quick checks.** On a pull request and in the release workflow, the `platforms` jobs and the jobs that need the real servers of TST-3 start only after the Linux checks of the same workflow run (`format`, `lint`, `unsafe`, `size`, `test`) have passed on the same commit. A commit that fails them takes no macOS or Windows runner. On a push to `main`, they passed on the head of the merged pull request, which `main` requires before a merge, so `platforms` starts at once, while the Linux checks run again beside it (CIN-1.13). On a pull request, the `platforms` jobs end as skipped: they run on every push to `main` and in the release workflow (CIN-4.3), so every commit of `main` is still built and tested on the four platforms of TEC-1.5. A `platforms` failure on `main` is fixed before any other pull request is merged.
- **CIN-1.8.** **Caches and time limits.** Every job has a time limit (`timeout-minutes`). Caches are keyed by the lock files and tool versions they depend on (`Cargo.lock`, `rust-toolchain.toml`, the pinned tool list), and a whole build directory (`target`) is never cached. A job that compiles Rust MAY cache the compiled third-party dependencies, never the crates of the workspace, keyed by the job, the platform, `rust-toolchain.toml` and `Cargo.lock`; the cache is written only on `main`, and pull requests only read it. A cache is written once the build that fills it succeeds, even when a later step of the job fails, so a cold cache is never cold twice. Every time limit leaves room for a build with a cold cache. The aim is a pull request whose checks end within 10 minutes **[Default]**.
- **CIN-1.13.** **What a push to `main` runs.** A push to `main` runs every check of `ci.yml`, the `platforms` jobs (CIN-1.7) and `coverage` (CIN-1.11), all at once: the `platforms` jobs do not wait for the Linux checks, which already passed on the head of the pull request. The Linux checks run again because two pull requests that each passed alone can fail together; on `main` that is found at the merge, not at the tag. They run beside the longer `platforms` jobs, so the run of `main` takes no longer. Every check runs again on the tag commit in the release workflow (CIN-4.3).
- **CIN-1.14.** **Where a pinned value comes from (from 0.10.0).** The SHA-256 of a program or a file of another release, or of an earlier release of this repository, that the build or CI uses is kept in this repository and compared before the file is opened. When its publisher signs a list of sums, the value is taken from that list only after its signature is verified against the repository and the release workflow of the publisher, and a check verifies the same whenever the pin changes. When the publisher signs no list, the pin says beside it where the value was taken from and on what day; these exceptions are a closed list, by name, in the check, so a publisher that signs its list is never one of them. A pin with neither fails.
- **CIN-1.9.** **One push per round.** A session pushes once per round of work or of review, after its checks pass, never once per commit.
- **CIN-1.10.** **A clean queue.** At each sweep (FLU-12.4), the specification author cancels every run that can no longer decide a merge: the run of a superseded commit, or of a pull request that is closed or carried by another. A cancelled run is never a cancelled check of a head commit.
- **CIN-1.11.** **Coverage floor (from 0.6.0).** The check `coverage` measures the line coverage of each crate with `cargo-llvm-cov` over `cargo test --locked --all-targets` on Linux x86-64, and fails when a crate is below its floor. The floors are in `coverage-floors.toml` at the root of the repository, one whole percentage per crate. A crate whose code runs only on another platform (`accipiter-windows-acl`) or only in another job (`accipiter-conformance`, `accipiter-benchmarks`) has no floor. The first floors are the values measured on the commit that adds the check, rounded down; the crates `accipiter-core`, `accipiter-identity`, `accipiter-receipt`, `accipiter-audit`, `accipiter-session`, `accipiter-storage`, `accipiter-semantic` and `accipiter-limits` have a floor of at least 75. A floor is raised by the pull request that raises its crate's coverage by a whole point or more, and lowered only with the maintainer's approval in that file, as a size exception is (ENG-3.5).
- **CIN-1.12.** **Documentation examples (from 0.6.0).** The crate documentation (`lib.rs`) of every library crate of the workspace holds at least one example that compiles and runs, showing the main use of the crate. The check `test` runs them and fails when a library crate has none.

## CIN-2 Scheduled

Each scheduled check is a workflow with a `schedule` trigger, that also runs by hand
(`workflow_dispatch`). A check that finds something opens one issue per finding, labelled
`spec` and `spec-defect` (FLU-4.1) for the specification author, and never a second issue for a finding that already
has an open one.

The start times are staggered with the other modules of the platform, so that no two start their heaviest runs in the same hour (eribertocz/ornis#35), and avoid the full hour, when the shared runners are busiest.

- **CIN-2.1.** **`advisories`**, daily at 07:29 UTC, from 0.5.0. It checks `Cargo.lock` against the RustSec advisory database with the advisory check of `deny.toml`, and opens an issue for each advisory that affects a dependency, naming the advisory, the crate and its version.
- **CIN-2.2.** **`fuzz`**, nightly at 05:13 UTC, from 0.5.0. It runs each target of TST-2.13 for 10 minutes **[Default]** with `cargo-fuzz` (decision 0037), starting from the seed inputs kept in `fuzz/corpus/<target>/`, which are invented. A crash, a time-out, or an answer that TST-2.13 forbids opens an issue with the smallest input that reproduces it, encoded in base64. An input that someone outside the company can send and that stops or holds the program is not published: the issue and the public log say only the target and the run.
- **CIN-2.3.** **`chaos`**, nightly at 06:07 UTC, from 0.9.0. Full injected failures (TST-2.11).
- **CIN-2.4.** **`upgrade`**, before each release, from 0.4.0. The upgrade test of TST-2.14 (ADM-8.3).
- **CIN-2.5.** **`upstream-watch`**, daily at 07:47 UTC, from 0.5.0. It reads the tags of the neighbors of RDM-5.4 (Menura, Mergus and `ornis`) and opens an issue labelled `spec` and `cross-module` when one publishes a tag that no issue names yet, so that the specification author reads it (RDM-5.5).
- **CIN-2.6.** **`mutants`**, weekly on Sundays at 04:41 UTC, from 0.10.0. It runs `cargo-mutants` over the crates with a floor of at least 75 in CIN-1.11 and publishes the mutation score of each as an artifact of the run. It reports and does not block. The surviving mutants of the functions that a rule names open one issue per crate, which lists those functions, and never one per function: a first run would otherwise open as many issues as functions (FLU-4.3).
- **CIN-2.7.** **`load`**, weekly on Saturdays at 04:23 UTC, from 0.9.0, and on demand. The load test of TST-2.10a.

## CIN-3 Rules of CI

- **CIN-3.1.** A check is added, removed or weakened only through a specification pull request approved by the maintainer (FLU-9).
- **CIN-3.2.** Workflow files live in `.github/workflows/` and belong to the maintainer (`CODEOWNERS`).
- **CIN-3.3.** A flaky test is not retried until it passes and is not disabled: an issue is opened and it is fixed. A test that fails sometimes is a failure.
- **CIN-3.4.** CI secrets are not available to pull requests; tests use only credentials of servers created for that run.
- **CIN-3.5.** **Linked issue.** A pull request names its issue in its description with `Closes #<number>`, as the template does. The `scope` and `issue-label` checks read that issue. A pull request that names no issue, or more than one, fails both checks; a specification pull request without an issue passes them.
- **CIN-3.6.** **Files of the issue.** Besides FLU-5.3, the `scope` check fails when an implementation pull request changes a path that its issue does not list under **Files**. An entry ending with `/` covers a directory and everything below it. Files under `.github/workflows/` are changed by an implementation pull request only when its issue lists them; that is how a 0.1.0 issue creates a workflow and how any other pull request is kept from changing one (test case 2).

## CIN-4 Releasing a version

- **CIN-4.1.** **Only the maintainer releases.** A version is born when the maintainer creates the tag `vX.Y.Z` on a commit of `main` (FLU-2). No workflow creates tags, and agents are denied that command (FLU-5.2).
- **CIN-4.2.** **Conditions.** Before tagging: every gate of the version green on that commit (RDM-3); the version's coverage scope closed (RDM-3.2); the dependencies of RDM-5 published; the release notes written, with every contract change (CON-1.5, RDM-8.10); the roadmap row and coverage scope of the version listing exactly what ships (RDM-8.11); the dry run of the delivery green on that commit (CIN-4.9); and every commitment to `ornis` kept or its delay already said (CIN-4.10). A patch version is tagged only under RDM-8.6.
- **CIN-4.3.** **What the release workflow does,** triggered by the tag, without agents:
  1. it checks that the tag points to a commit of `main` whose push run is green (CIN-1.13; a job that only the release runs may be skipped there), and that it matches the version in `Cargo.toml`; it runs every check of `ci.yml` and the `platforms` jobs on that commit (CIN-1.7); if any fails, it publishes nothing;
  2. it builds the binaries for the four platforms of TEC-1.5, reproducibly, with `--locked`;
  3. it assembles and signs the delivery files of CIN-4.8, each with its own provenance;
  4. it runs `ornis-delivery check` on them (CIN-4.9);
  5. it attaches to the release: the delivery files and their signatures, every contract schema, `openapi.yaml`, the traceability table (TST-1.4) and the compatibility matrix (CIN-5).
- **CIN-4.3a.** **A cut of the network (from 0.9.0).** Moving a file between jobs and downloading the locked dependencies are tried up to three times, with a pause; after the third failure the job stops. A step that checks something is never tried again (CIN-3.3).
- **CIN-4.3b.** **A scheduled run does not stop a release (from 0.11.0).** The check of the tag fails on a check run of that commit that failed or has not ended. A run that a schedule started, and that has not ended, is the exception when the same workflow already ended well on that same commit: it is not counted, and the release says its name. A scheduled run that failed always counts.
- **CIN-4.4.** If any step fails, nothing partial is attached: the release stays without artifacts and is corrected with a new patch version. A published tag is never moved or reused.
- **CIN-4.5.** **Verification by whoever installs.** The documentation of each release explains how to check a file with `ornis-delivery check`, with its Sigstore bundle, and with its SHA-256 sum.
- **CIN-4.6.** **Installation guide.** From 0.4.0, the repository holds `docs/installation.md`, kept true for the version on `main` and checked against it before each tag (CIN-4.2). It explains, in order: downloading a release and verifying it (pointing to `docs/verify-a-release.md`, CIN-4.5); the smallest configuration that starts a replica (ADM-2.1, ADM-2.2), with every secret named and none written in it; starting the server; checking it with `GET /healthz` and `GET /readyz` (API-9.1, API-9.2); upgrading from the previous minor version, which before 1.0.0 stops every replica first, after taking a copy (ADM-8.3, ADM-9), with each form that was replaced and how it is written now (RDM-9.1); and uninstalling, naming what stays behind in the places the operator owns (OPS-2). For clients, it states the base address `https://<host>:<port>/v1/` (API-1.2), that `/v1` never breaks an existing client, and that before 1.0.0 the contracts may change between minor versions, each change with a new version of the contract and listed in the release notes (CON-1.5): a client declares the minor versions it was tested with. The guide invents no behavior: each step cites the rule it relies on.
- **CIN-4.7.** **Container image (from 0.6.0).** Every release publishes one official container image for `linux-x86-64`, built from the binaries of its archive, byte for byte, never rebuilt. It holds only the binaries and what they need to run, authorities for TLS included; runs as an unprivileged user with a read-only root file system; declares its places as volumes; and by default runs `serve` with `/etc/accipiter/accipiter.toml`, with `probe` (ADM-10.2) as its health check. It is attached as an OCI archive and pushed to `ghcr.io/eribertocz/accipiter` under the tag `<version>`, with the same digest, only after CIN-4.9 passes. `docs/installation.md` explains how to verify and run it.
- **CIN-4.8.** **The delivery files (from 0.6.0).** A release is a delivery of kind `service` under the contract C6 1.0 of `ornis`, and 1.1 from 0.7.0 (`spec/delivery/` of `ornis`, `DLV-2` to `DLV-5`), which decides names, contents and forms:
  1. one archive per platform of TEC-1.5, with `accipiter`, `accipiter-worker`, `LICENSE` and `NOTICES` at its root. `NOTICES` holds the license text of every third-party component compiled into the binaries, DuckDB and what it embeds included, generated from the locked dependencies;
  2. one CycloneDX bill of materials per archive, which describes both binaries and every component, each with an SPDX license;
  3. the image of CIN-4.7, the release sheet and the checksums file, which replaces `SHA256SUMS`;
  4. one Sigstore bundle per file, `<file>.sigstore.json`, with SLSA provenance whose only subject is that file, signed without a key by the release workflow on the tag.

  The Linux binaries need the GNU C library 2.34 or earlier and, besides its own libraries, no other; the Windows ones need no library that Windows does not bring; the macOS ones run on macOS 14. The release sheet is generated and holds only what is true of the version: a function that the version does not offer is `null` or is not declared. It declares `stopped_copy` as its backup method, with `accipiter backup verify` (ADM-10.9). From 0.7.0 it also declares the optional bindings of C6 1.1: `issuer_keys.scope_claim` (IDN-6.2) and `peer_places`, with the place `gold` of `mergus` in `mergus.location` (ADM-10.14); and from 0.8.0 `loopback_http` (API-2.2a). The same commit gives byte-identical files, the bundles excepted.
- **CIN-4.9.** **The delivery check.** Before anything is published, the release workflow runs `ornis-delivery check` of the newest release of `ornis` that supports the declared contract, pinned by version and hash, on the signed files; any finding stops the release (CIN-4.4). A **dry run** builds the same files by the same scripts, without signing or publishing, and runs the same check: it passes only when the sole findings are those of the missing signatures. It runs on every pull request that changes a script or workflow of the release or the version, on every push to `main` that changes the release sheet, as each version does, and on demand on `main`. Outside pull requests it also makes the check of CIN-4.3 step 1, for the tag that the commit would get, once every other check of the commit has ended.
- **CIN-4.10.** **Commitments to `ornis`.** Each thing promised to `ornis` on #348 with a version has an open issue in that version from the day it is promised. Before every tag, the specification author reads all of #348 and compares each promise with what ships. One that will not be met is said there, with its new version and date, before the tag, never after; the version is not tagged until then. A request of any other module accepted with a version (for example those of Nucifraga, #501 and #505) is kept in the same way: the roadmap row of the version names it, its issue stays open until it ships, and the specification author reads that issue when planning the version and before its tag.

## CIN-5 Compatibility matrix

- **CIN-5.1.** From 0.3.0, every release publishes `compatibility-matrix.json` and its Markdown table, generated from the results of the release workflow on the tag commit, which runs every check of `ci.yml` there, the `platforms` jobs included (CIN-4.3). They are never written by hand.
- **CIN-5.2.** Each row states: Accipiter version and commit; platform; Menura version; engine and its exact version (DuckDB; ClickHouse with the version of its time-zone data); contract version of the Mergus manifest; identity providers and their versions; MCP protocol version and ADBC driver version; and tests passed over the total.
- **CIN-5.3.** Support is claimed only for the rows of the matrix. A combination it does not list is unverified, and documentation cites the matrix instead of repeating versions.
- **CIN-5.4.** If a check a row depends on did not pass or did not run on that commit, the workflow fails and attaches no matrix.

## Checks on the agent's machine

Before every push, the implementer runs `just check`, which groups: `format`, `lint`, `size`,
`test`, `dependencies`, `dependency-graph`, `boundaries`, `rule-coverage`, `contracts`, `openapi`
and `spec-structure`. The pull request template requires it.

## Test cases

| # | Case | Expected result | Rule |
|---|---|---|---|
| 1 | A pull request with a blocking check red | GitHub does not allow the merge | CIN-1 |
| 2 | An implementation pull request that changes a workflow its issue does not list | The `scope` check fails | CIN-3.1, CIN-3.6 |
| 10 | An implementation pull request that changes a file its issue does not list | The `scope` check fails | CIN-3.6 |
| 11 | A pull request whose description names no issue | `scope` and `issue-label` fail | CIN-3.5 |
| 3 | An action referenced by tag instead of hash | The workflow check fails | CIN-1.3 |
| 4 | A tag on a commit that is not on `main` | The release workflow fails; nothing is attached | CIN-4.3 |
| 5 | Tag `v0.3.1` with `Cargo.toml` at `0.3.0` | The workflow fails | CIN-4.3 |
| 6 | A published binary | Its provenance attestation verifies | CIN-4.3, CIN-4.5 |
| 7 | The build of one platform fails during release | No artifact is attached | CIN-4.4 |
| 8 | A published release | Includes matrix, traceability, schemas and bill of materials | CIN-4.3 |
| 9 | A matrix row whose check did not run | The workflow fails | CIN-5.4 |
| 12 | Two commits pushed to one pull request a minute apart | The run of the first is cancelled in every workflow; the run of the second reports every check | CIN-1.4 |
| 13 | A pull request that changes only `spec/roadmap.md` | The code checks of CIN-1.5 end as skipped; `spec-structure`, `rule-coverage`, `scope`, `co-author`, `issue-label` and `contracts` run; the pull request can be merged | CIN-1.5 |
| 14 | A pull request that changes only `spec/reference/error-codes.md` | Every check runs, because code reads that file | CIN-1.5, CIN-1.6 |
| 15 | A pull request that changes `spec/roadmap.md` and one code file | Every check runs | CIN-1.5 |
| 16 | A test of the code that reads a file under `spec/` the list does not cover | The check of CIN-1.6 fails, naming the path | CIN-1.6 |
| 17 | A push to `main` that changes only `spec/` | Every check runs | CIN-1.5, CIN-1.13 |
| 18 | A pull request that lowers the coverage of `accipiter-core` below its floor | `coverage` fails, naming the crate, its coverage and its floor | CIN-1.11 |
| 19 | A library crate whose `lib.rs` holds no example | `test` fails, naming the crate | CIN-1.12 |
| 18 | A pull request whose `lint` fails | No `platforms` job starts | CIN-1.7 |
| 19 | A job of any workflow without `timeout-minutes` | The workflow check fails | CIN-1.8 |
| 20 | Three pushes to `main` while a run of `ci` runs | The run goes on; the second push's waiting run is cancelled; the third runs next | CIN-1.4 |
| 22 | A pull request that changes code | `platforms` ends as skipped; the Linux checks run | CIN-1.7 |
| 23 | The push to `main` of that change | `platforms` starts at once on macOS x86-64, macOS ARM64 and Windows x86-64, without waiting for `format`, `lint`, `unsafe`, `size` and `test`, which run at the same time; `coverage` runs | CIN-1.7, CIN-1.13 |
| 25 | The push to `main` of a change of `Cargo.lock` | Each Rust job runs its check and writes its cache for the new key; the next pull request reads it | CIN-1.8, CIN-1.13 |
| 26 | A `platforms` job whose cache is cold and whose test fails | The job fails; its dependency cache is written; the next run of the job starts warm | CIN-1.8 |
| 27 | A tag `v0.6.0` | The release workflow runs every check of `ci.yml` and `platforms` on the tag commit; the matrix is built from that run | CIN-4.3, CIN-5.1 |
| 24 | A pull request run with a warm dependency cache of `main` | Third-party crates are not compiled again; no workspace crate is restored from the cache; nothing is written to the cache | CIN-1.8 |
| 21 | A pull request that changes only `spec/roadmap.md` and `spec/INDEX.md`, with the line `spec/INDEX.md conformance` | `conformance` runs; the other code checks of CIN-1.5 end as skipped | CIN-1.5, CIN-1.6 |
