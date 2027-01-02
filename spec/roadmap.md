# Roadmap

## Purpose

The order in which Accipiter is built, from 0.1.0 to the MVP (1.0.0): what enters each version,
the gates a version must pass, what it needs from Menura and Mergus, and what 1.0.0 guarantees.

## Depends on

[`engineering/testing.md`](engineering/testing.md), [`engineering/continuous-integration.md`](engineering/continuous-integration.md), [`contracts/README.md`](contracts/README.md) (CON-1.5), [`behavior/errors.md`](behavior/errors.md) (ERR-3).

## RDM-1 Principles

- **RDM-1.1.** Versions follow semantic versioning. Before 1.0.0, a minor version MAY change the contracts, and each change is recorded in its release notes (CON-1.5). From 1.0.0, the contracts are frozen in major version 1.
- **RDM-1.2.** A version is released only when **all** of its gates (RDM-3) pass in CI.
- **RDM-1.3.** Every version leaves something usable end to end. No version delivers half a function.
- **RDM-1.4.** **Security is not postponed.** From the first version that delivers data (0.3.0), every piece of data leaves with: a validated identity (`behavior/identity/`), start and end records in the audit log, and a signed receipt. No version relaxes a security rule to arrive sooner.
- **RDM-1.5.** The order of the versions does not change without the maintainer's approval.

## RDM-2 Path to the MVP

| Version | What enters | Specification | What can be done at the end |
|---|---|---|---|
| 0.1.0 | Repository, CI, architecture rules, contracts with schemas and examples, configuration and its validation, `accipiter check` | `architecture/components.md`, `contracts/`, `engineering/`, `behavior/admin/configuration.md` (part) | Validate contracts and configurations |
| 0.2.0 | **Full identity:** issuers, validation, ceilings, scopes, roles and attributes, RFC 9728 metadata, attack catalog, simulator, development mode; the transport of the API door, so that there is something to accept or reject. Introspection (IDN-9) comes in 0.3.0, with the secrets store its client secret needs | `behavior/identity/`, `doors/api/transport.md` | Accept or reject any request correctly |
| 0.3.0 | **First query:** ten-stage request path, errors, basic API door (`/v1/query`), DuckDB executor with one worker process, limits per query and per user, start and end records, signed user-level receipt; registering and activating a model; one publication adopted at start-up, over live sources; object storage, secrets and observability | `architecture/` (rest), `behavior/admin/models.md` (part), `behavior/request-path.md`, `behavior/errors.md`, `executors/duckdb*.md`, `behavior/limits/basic.md`, `doors/api/` (part), `behavior/audit/records.md`, `behavior/receipt/user-receipt.md`, `behavior/receipt/result-fingerprint.md` | The first number, over test data, with its receipt |
| 0.4.0 | **Session and real Mergus data:** tickets, adoption of publications, reads pinned by catalog (DuckLake catalogs of the Mergus manifest contract 1.3.0), `readable_until`, live tables; upgrade without stopping between consecutive versions; start-up key checks; direct TLS and bounded connections of the API door; issuer exchanges that hold only the requests that need them; the installation guide | `behavior/session/`, `executors/duckdb.md` (part), `doors/api/transport.md` (part), `behavior/identity/token-validation.md` (part), `behavior/admin/operations.md` (part), `architecture/` (part) | Read real Mergus data, all from the same moment |
| 0.5.0 | **Full audit log:** chain, seals, encrypted sealed part, personal-data marks, reading, verification and expiry; storage places on a local directory for a single replica (decision 0111). **What a one-computer installation needs** (requests of `ornis`, #348): trusting an issuer certified by an authority of the operator; a copy of the seals outside the computer, with RFC 3161 time stamps; a record of every change of issuers and scope ceilings; verifying a backup through the audit chain | `behavior/audit/`, `architecture/storage.md` (part) | Audit everything that happened |
| 0.6.0 | **Full receipt:** auditor and operator levels, verify, compare, session summary, key rotation and revocation. **Delivery under the contract C6 1.0 of `ornis`** (#348): archives, release sheet, signatures and container image, and what an installer relies on (decision 0120) | `behavior/receipt/`, `behavior/admin/delivery.md` | Show where every number comes from |
| 0.7.0 | **Discover:** catalog, search, what can be combined, values, search by value, freshness, news, capabilities, explain. The release sheet of C6 1.1, with the place of Mergus given as `ornis` gives it (ADM-10.14, #348) | `behavior/discover/`, `behavior/admin/delivery.md` (part) | Know what can be asked |
| 0.8.0 | **Cache:** two tiers, encryption, partition by engine, withdrawn publication, purge. **Plain HTTP on one computer** (request of `ornis`, #348, decision 0127) declared in the release sheet as `loopback_http` of C6 1.1, and the scopes that are in both claims of a token (IDN-6.2a) | `behavior/cache.md`, `doors/api/transport.md` (part) | Answer at once what was already computed |
| 0.9.0 | **Lanes and fairness:** the lanes `emergency`, `screen`, `external` and `agents` (`background` and `warm` start with their functions, in 0.11.0, LIM-2.4b), process groups, fair queuing, quotas, circuit breaker, slow clients; the clients of an issuer that go to the lane `agents` (#505, REQ-3.8); the status of the lanes for operators, and the load test (#286). Reading what Mergus 0.9 publishes, manifest contract 1.5.0 (request of `ornis`, #536). Menura 1.7.0, with `filters` in a question. The summaries of the expiry of the audit log are signed, and what they cover is verified before it is deleted (#533). The injected failures (TST-2.11) | `behavior/limits/`, `behavior/admin/operations.md` (part), `behavior/audit/reading-and-expiry.md` (part) | Serve many without one delaying another |
| 0.10.0 | **MCP door.** Menura 1.8.0, with subtotals in a question. The catalog says which fields are personal (request of Nucifraga, #501). `storage.seals_copy.url` as an absolute path (#348) | `doors/mcp.md`, `doors/mcp-tools.md`, `behavior/discover/` (part), `behavior/admin/delivery.md` (part) | An AI agent can query |
| 0.11.0 | **Jobs:** background, export, pages, batch, check and estimate, warm, with the administration of the warm plan (ADM-7.2); the tools of the MCP door for them, and `result_ref`, the complete result of a large answer to an agent (decision 0132). The runner of the conformance suite and its first cases (CFS-4.8, decision 0138). A fingerprint of a result that costs less per row, `acc-fp2`, which replaces `acc-fp1` (request of Ceyx, #586, decision 0140). When Mergus 0.10 is published, reading what it publishes (#581). When Menura gives it, whether a metric adds and whether higher is better (#501); when `ornis-delivery` knows it, the release sheet of C6 1.2 with `machine_clients`, `agent_clients` and `outside_place` (ADM-10.15, #348) | `behavior/jobs/`, `doors/api/` (rest), `behavior/admin/operations.md` (part) | Heavy reports and instant dashboards |
| 0.12.0 | **Administer and repeat:** rehearsal, rollback and withdrawal of models, repeat, status, alarms, configuration reload, key rotation, maintenance and backup; moving storage places from a local directory to object storage (decision 0111); receiving the aliases of persons after a change of identity provider (request of `ornis`, #348). **Requests of Nucifraga** (#505): the figures of a draft of the model (REQ-3.5), what changed between two publications (REQ-3.14), administration that is safe to repeat (REQ-3.10), usage by month and table (REQ-3.15), a name for each thing (REQ-3.12), and the proof of a person in the greatest acts when its format is published (REQ-3.6). **Access by group and joint change** (decision 0130): reading the content of a registered model, activating only over the version expected, activating and withdrawing the previous one in one action, and adopting a new model together with the publication that waits for it | `behavior/admin/` | Operate safely and audit in depth |
| 0.13.0 | **ClickHouse:** executor, option C for the version, live tables | `executors/clickhouse.md` | Use the second data store |
| 0.14.0 | **SQL door:** Flight SQL and ADBC | `doors/sql.md` | An analyst can query from Python |
| 0.15.0 | **Hardening:** measured performance targets, continuous garbage requests, injected failures, coexistence of versions, full parity tests | `engineering/performance.md`, `engineering/testing.md` | Trust it under load and failures |
| 0.16.0 | **Total review:** the whole product reviewed in seven areas, each closed with its findings fixed and tested (RDM-3.4, decision 0121) | Every file | Release candidate |
| **1.0.0** | Nothing new. Every gate; contracts frozen | — | **MVP** |

- **RDM-2.1.** "Part" and "rest" in the specification column mean: the rules of those files the version needs. Exactly which rules is stated by the coverage scope of each version (RDM-3.2), which is the authority: every rule enters exactly one version.

## RDM-3 Gates

- **RDM-3.1.** A version closes only when its gates pass. 1.0.0 needs all of them.

| Gate | Checkable criterion | Since |
|---|---|---|
| **Conformance** | Every rule in the version's scope is covered (CFS-4), and every row of the "Test cases" tables of its files is a passing test | 0.1.0 |
| **Security** | Every required row of the threat model and of the identity attack catalog (THR-2.1); the isolation and silence tests (TST-2.4, TST-2.5) of everything the version delivers | 0.2.0 |
| **Traceability** | No data leaves without a start record and a signed receipt; a test checks it with the audit log down and with the signing key unreachable | 0.3.0 |
| **Fidelity** | The Menura conformance suite, run through Accipiter's executors, gives the expected results (EXD-8, EXC-7.2) | 0.3.0 |
| **Consistency** | Publications during sessions and a defective publication (TST-2.8); from 0.8.0, also a withdrawn publication (SES-6.8) | 0.4.0 |
| **Reproduction** | A repeat gives the same fingerprint; a receipt verifies with third-party tools; an altered audit log is detected (TST-2.9) | 0.6.0 |
| **Parity** | Same values, fingerprint and rejection through every door that exists in the version (TST-2.6) | 0.10.0 |
| **Injected failures** | TST-2.11 for what the version delivers | 0.9.0 |
| **Compatibility** | Every contract example validates against its schema; version N+1 reads the data that version N left, written by the release binary of N; from 1.0.0, N also keeps working on what N+1 writes (ADM-8.3, TST-2.14) | 0.4.0 |
| **Platforms** | Build and tests on the four platforms of TEC-1.5, with the same fingerprints (TEC-1.6) | 0.1.0 |
| **Performance** | The targets of OPS-7 measured and met | 0.15.0 |
| **Engineering review** | An independent review of the architecture and the engineering practices, with every finding closed (RDM-3.3) | 0.5.0 |

- **RDM-3.2.** **Coverage scope.** Every version declares, in a repository file (`spec/coverage/<version>.md`), the list of rules that enter it. The conformance gate is checked against that list. A rule enters the scope when its function is implemented; it never leaves it.

- **RDM-3.3.** **Engineering review.** Before 1.0.0, Accipiter MUST be shown to have first-class architecture and software engineering practices, not assumed to. A review independent of the sessions that wrote the code examines the whole repository at the candidate commit:
  - **Architecture.** One responsibility per crate, module and file; dependencies pointing one way (ENG-2); the core naming no engine and no protocol (ENG-1); ports with test implementations; no global mutable state.
  - **Engineering.** Every rule of `engineering/standards.md`, including the exceptions of `size-exceptions.toml`, each still justified; typed errors with registered codes; documentation of every public item; no weakened check.
  - **Evidence.** The conformance suite runs black-box against the release binary (CFS), not only tests named after rules; every row of the "Test cases" tables is a passing case; the attack catalog, traceability, reproduction and parity gates pass on that commit.
  - **Operation.** The installation guide (CIN-4.6) followed from scratch on a clean machine of each platform of TEC-1.5 works as written.

  The review is written in `spec/reviews/<version>.md`, inside the specification scope (FLU-5.6), so that the specification author writes it: each finding with its severity, the rule or practice it breaks, and its resolution. A finding is closed when it is fixed and tested, or when the maintainer records a decision that accepts it with its reason. A lighter review of the same headings is made before 0.5.0 and before 0.10.0, so that drift is found early; 1.0.0 is tagged only after a full review with no open finding (CIN-4.2).

- **RDM-3.4.** **Total review.** 0.16.0 reviews the whole product with every function already built. It has one phase per area, in this order, and each phase has its own issues (FLU-4.3):
  1. **Security.** Every row of the threat model and of the attack catalog, tried against the release binary; permissions, keys and dependencies.
  2. **Unbreakable data.** Power loss, full disk, damaged files, backup and restore, upgrade and return; how the publications of Mergus are read. Nothing is lost or altered without being detected.
  3. **Lineage.** Every number followed from the result, through its receipt, model and publication, to its source tables, with third-party tools.
  4. **Quality of results.** Exact values and the same fingerprints on the four platforms and through every door.
  5. **Speed.** The targets of OPS-7 measured again on the final product, and the slowest paths improved.
  6. **Scalability.** Many users, replicas and large results at once, with fairness between them.
  7. **Maintainability.** The engineering review of RDM-3.3, which this phase carries out, and the guides.

  A phase is written in `spec/reviews/0.16.0.md` and closes as RDM-3.3 says: every finding is fixed and tested, or accepted by a recorded decision of the maintainer. A new function enters 0.16.0 only when its plan names it (RDM-8.1). Accipiter has no screens (ADM-1.6) and does not own the data store: the review covers what it gives to the applications that show it, and what it reads from Mergus.

## RDM-4 What each version leaves out

- **RDM-4.1.** Before 1.0.0, a function that does not yet exist in the version answers `ACC_NOT_YET_AVAILABLE`, naming the function and the version that will add it. A function never answers partially, nor without a rule it needs.
- **RDM-4.2.** A door that does not yet exist does not listen on its port.
- **RDM-4.3.** If a function depends on a later version, it is delivered in its minimal form only if that form meets every rule that applies to it. For example: without the cache (before 0.8.0), no result is stored; without lanes (before 0.9.0), every request goes to one lane with the general limits; without sessions (before 0.4.0), every request is pinned on its own (REC-5.2).
- **RDM-4.4.** `ACC_NOT_YET_AVAILABLE` disappears in 1.0.0. What 1.0.0 does not offer answers with the codes of the RDM-6 table.

## RDM-5 Dependencies on Menura and Mergus

Versions each Accipiter version is built and tested with (RDM-5.2). "Mergus" means the published
manifest contract and examples, read at that tag or commit (TST-3.5). Whether each need is
published yet is not kept here: it is on the dependency board (`eribertocz/ornis#28`) and in
`.claude/handoff.md`.

| Accipiter version | Menura | Mergus |
|---|---|---|
| 0.3.x | 1.2.2 (DuckDB 2.0.0) | Commit `d69708fd`, manifest contract 1.0.0 |
| 0.4.0 | 1.5.0 (DuckDB 2.0.1) | Release v0.7.0, commit `c0279481`, manifest contract 1.3.0 (`catalogs[].data_path`) |
| 0.5.0 | 1.6.2, tag `v1.6.2`, commit `04a91693`, compiled-plan contract 1.5.0 (`filter_terms`, PLN-9) | Release v0.7.0, commit `c0279481`, manifest contract 1.3.0 (`tables[].pii`, since contract 1.1.0) |
| 0.6.0 | 1.6.2, tag `v1.6.2`, commit `04a91693` | Release v0.8.0, commit `9989f394`, manifest contract 1.4.0; also reads the manifests of v0.7.0, contract 1.3.0 (decision 0123) |
| 0.7.0 | As 0.6.0 | As 0.6.0 |
| 0.8.0 | As 0.6.0. Menura 1.7.0 was published on 2026-12-24, with 0.8.0 already built and proved with 1.6.2: the maintainer left it for 0.9.0 (decision 0089, note of 2026-12-25) | As 0.6.0 |
| 0.9.0 | 1.7.0, tag `v1.7.0`, commit `1f5b3a1a`, compiled-plan contract 1.6.0 and query contract 1.4.0 (`filters`) | Release v0.9.1, commit `18500eee`, manifest contract 1.5.0; also reads the manifests of v0.7.0 and v0.8.0 (decision 0129) |
| 0.10.0 | 1.8.0, tag `v1.8.0`, commit `bf1ac61a`, compiled-plan contract 1.6.0 and query contract 1.5.0 (`grouping_sets`), the last one published when the work on #561 started | As 0.9.0 |
| 0.11.0 | 1.8.0, as 0.10.0; 1.9.0 if it is published before the last issue of the version starts | As 0.10.0; 0.10 if it is published before the last issue of the version starts (#581) |
| 0.12.0 and later | Set when the version is planned | Set when the version is planned |

What each version needs from them:

| Accipiter version | Needs | From |
|---|---|---|
| 0.3.0 | Executor contract (EXE), with EXE-1.2 corrected | Menura 1.2.0 |
| 0.3.0 | JSON Schema of the manifest with examples | Mergus |
| 0.3.0 | An example manifest with a `live` table of engine `duckdb` | Mergus |
| 0.4.0 | `catalogs[]`, `freshness`, `readable_until`, pins | Mergus, first issue of its phase 0.5 |
| 0.5.0 | Personal-data tags per column in the manifest; `dependencies` | Mergus (MG-REQ-1037); Menura |
| 0.6.0 | Delivery contract C6 1.0 and its check `ornis-delivery` | `ornis` 0.2.1 (published) |
| 0.5.0 | The comparisons of a compiled filter (menura#863, `filter_terms`), for `asked.filters` (AUD-4.11) and, in 0.6.0, the values of the technical receipt (RCP-6.5a) | Menura 1.6.0 |
| 0.8.0 | Withdrawn-publication marker | Mergus phase 0.7 (MG-REQ-0256) |
| 0.8.0 | Cache separation by engine, declared | Menura 1.2.0 |
| 0.7.0 | Metrics per dataset in `describe`; `sources` in `dependencies` | Menura 1.2.0 |
| 0.7.0, later | Stable identifier `id`; `business` extension | Menura 1.5.0 |
| 0.12.0, if published | The format of the proof of a person (FMT-6) with its test kit; Accipiter keeps its own list of accepted keys in the configuration (#505, REQ-3.6) | Nucifraga 0.5 |
| 0.11.0, if published | A delivery check, `ornis-delivery`, that knows C6 1.2 (#348) | `ornis` 0.4.0 |
| 0.11.0, if published | Whether a metric adds and whether higher is better (menura#1008) | Menura 1.9.0 |
| 0.13.0 | ClickHouse dialect | Menura 1.1.0 |
| After the MVP | The permissions document, `menura.permissions` 1.0.0 (decisions 0131 and 0142) | The version of Menura that publishes it, without a date |
| After the MVP | A pointer and a complete manifest for each draft, with its author, state, expiry and the publication it starts from (decision 0130) | Mergus, not requested yet |
| After the MVP | Versioned tables in ClickHouse | Mergus phase 1.5 (MG-REQ-0244) |
| After the MVP | Parameters in the SQL form | Menura 1.6.0 |

- **RDM-5.1.** If a dependency is not published when Accipiter reaches that version, development runs against the already merged specification of the other module and against the examples that module publishes, never against examples written by Accipiter (TST-3.5). An item that needs a dependency is released only once that dependency is published and its tests pass against it; until then the item is unfinished and moves to the next version (RDM-8.2, RDM-8.9).
- **RDM-5.2.** Every Accipiter version declares the exact Menura versions it supports and the contract versions of the Mergus manifest it reads, in the table above and in its release notes (RDM-8.10).
- **RDM-5.3.** **Adopting Menura releases.** Each Menura minor version is supported from the first Accipiter minor version released after it is published, as a dependency update. Query capabilities Menura adds reach clients through the doors unchanged (PRI-5), so they need no Accipiter rule of their own.
- **RDM-5.4.** **Neighbors.** The neighbors of Accipiter are the modules it depends on directly, as this section declares them: Menura and Mergus; and `ornis`, the installer of the platform, whose delivery contract (C6) the releases of Accipiter meet and whose open requests name Accipiter. Each version of Accipiter names the exact version of each neighbor it needs, in the tables above (RDM-5.2).
- **RDM-5.5.** **Reading the neighbors.** The specification author reads the last release of every neighbor, its release notes and its roadmap: at the start of every specification session, before any other work (FLU-12.9); before presenting the plan of a version; before a version is released (CIN-4.2); and when an automatic watch of a neighbor reports a change. A neighbor's version is always taken from its published release (its tag and its release notes, or the changelog at that tag), never from memory.
- **RDM-5.6.** **The plan names its neighbors.** The first line of the plan of every version names, for each neighbor, the version it needs and whether that version is released on the day the plan is presented, for example: "needs Menura 1.6.0, not released; needs Mergus 0.7.0, released".
- **RDM-5.7.** **Changes are reported at once.** When a neighbor's release answers something Accipiter asked for, or changes what a planned version needs, the specification author tells the maintainer at once, with its effect on the plan and a recommendation (FLU-11.3).

## RDM-6 What 1.0.0 guarantees

| Guaranteed | Not offered in 1.0.0 (rejected with an error, never answered differently) |
|---|---|
| Three doors: full API, read-only MCP, Flight SQL with ADBC | PostgreSQL, MySQL, JDBC, ODBC, DAX, MDX, GraphQL |
| OAuth 2.1 with several issuers, ceilings and scopes; DPoP in the API | mTLS; users or passwords of its own |
| Sessions that pin model, publication, "today" and time zone | Mixing publications in one session |
| Signed receipt in three levels; exact repeat inside the Mergus window | Repeating outside the window or over live tables |
| Chained and sealed audit log | — |
| Cache with no time expiry for versioned data | Cache of live tables |
| DuckDB over DuckLake with pinned reads; ClickHouse with live tables | Iceberg, Delta and loose Parquet files, DuckLake catalogs in PostgreSQL and data in object storage (`ACC_EXD_PIN_KIND_UNSUPPORTED`); remote DuckDB server (Quack) |
| Six lanes with fair queuing and quotas | — |
| Jobs, export to Parquet and Arrow, pages, batch, warm | CSV and spreadsheets; notifications to external addresses |
| Contracts frozen in major version 1 | — |

## RDM-7 After the MVP

| Version | Content | Depends on |
|---|---|---|
| 1.1.0 | Versioned tables in ClickHouse: cache, repeat and sessions in the past | Mergus phase 1.5 |
| 1.2.0 | Pins `iceberg_snapshot`, `delta_version`, `parquet_files` and `connect` | — |
| 1.3.0 | Parameters in prepared statements of the SQL door | Menura 1.6.0 |
| 1.x | MCP tasks extension; `PollFlightInfo` in the SQL door | Support in the common clients |
| 1.x, the first after Mergus publishes this way | DuckLake catalogs in PostgreSQL with their data in object storage, the Mergus profile `cloud`, read with a role that can only read (decision 0136) | Mergus: publishing to a `cloud` gold |
| 1.x | Remote DuckDB executor (Quack) | Quack declared stable by DuckDB; after the `cloud` profile |
| 1.x | Signing keys in a hardware security module or a key service (OPS-4.4) | — |
| 1.x | Shared state server, if per-replica limits are not enough (OPS-3.4) | The maintainer's decision |
| 1.x | mTLS | — |
| 1.x, first | Break down a change by dimensions, and what is usual for a metric (#505, REQ-3.13 and REQ-3.16) | Menura: the compiled form of both |
| 1.x, the first after Menura publishes it | The permissions document: who sees what, apart from the model, stored and activated by Accipiter and written by Ceyx (decisions 0131 and 0142) | Menura: the document, without a date |
| 1.x | Sessions over data that Mergus has not published, for its author and its reviewers (decision 0130) | Mergus: the documents of a draft |
| No version yet | The Apache Ossie REST API over the registered models, off by default: first reading and validating, later writing (decision 0122) | Ossie: an official release that includes the API; for writing, also a client that needs it |
| No version yet | Ontology questions: a question over a model's map of concepts and relationships, which Menura lowers to an ordinary query; Accipiter executes it under every existing rule and offers it through the doors (decision 0110) | The three conditions of decision 0110; the maintainer's decision |

The applications that use Accipiter (Ceyx, Nucifraga, a connector for Power BI) have their own
roadmaps in their repositories.

## RDM-8 Release policy

Decided by the maintainer on 2026-12-13 (decision 0102). These rules decide what a version
holds and when it ships; the gates of RDM-3 and the conditions of CIN-4.2 still decide whether
it may ship.

- **RDM-8.1.** **Theme first.** Each minor version (X.Y.0) has one theme, planned in this roadmap before work starts: a coherent set of features that a user adopts together (the "What enters" column of RDM-2 and RDM-7).
- **RDM-8.2.** **Target date.** Each minor version has a target date in the table below, set by the maintainer no later than when its work starts. On that date the version ships with what is complete; any unfinished item moves to the next version. The date moves later only for a defect that would make the release unsafe. When every item of the version's theme is complete (RDM-8.3) and every gate passes before the target date, the version MAY ship earlier; the freeze of RDM-8.5 then starts when the maintainer announces the early date.
- **RDM-8.3.** **Release only complete items.** An item ships only when it is merged, tested and documented. A single feature never justifies a release by itself.
- **RDM-8.4.** **Accumulate on `main`.** Between releases, finished work stays on `main` unreleased. Unfinished items are never shipped half-done (RDM-1.3). No pull request of the next version is merged before the current version is tagged: its work waits, reviewed and green, and merges after the tag (FLU-14.1).
- **RDM-8.5.** **Freeze.** On the last day of a version, the day of its target date (RDM-8.12), only fixes are merged: no new feature, contract field or rule.
- **RDM-8.6.** **Patches are for fixes only.** A patch version (X.Y.Z) corrects a bug, a security issue, or an engine or dependency pin that another project needs. It never adds a feature, a contract field or a rule. It is tagged from `main` when `main` holds no unreleased feature; otherwise the fix ships in the next minor version.
- **RDM-8.7.** **No maintenance branches.** Only the latest version is supported. A fix that cannot wait for the target date is shipped by tagging the next minor version early from `main`, which only ever holds complete items (RDM-8.3, RDM-8.4). The compatibility gate (ADM-8.3) still applies: the data of the previous version passes to the new one.
- **RDM-8.8.** **Major versions break contracts.** A major version (X.0.0) is the only place for breaking changes, announced in this roadmap at least one minor version ahead, with the replaced behavior deprecated in the meantime. Before 1.0.0, nothing is deprecated: what is replaced is deleted in the same version (RDM-9.1), and a contract changes as RDM-9.4 states.
- **RDM-8.9.** **Cross-project needs.** A request from another project goes into the next planned release of its kind (patch or minor), not into a release of its own, unless it blocks that project's production use.
- **RDM-8.10.** **Release notes.** Every release publishes notes written for its users: what was added, changed, fixed, removed and, from 1.0.0, deprecated, with the contract versions it produces and accepts. For each form that was replaced they say what changed and how it is written now (RDM-9.1).
- **RDM-8.11.** **Plan, then tag.** Before tagging, the RDM-2 row of the version and its coverage scope (RDM-3.2) list exactly what shipped; anything moved out is listed in a later row, never dropped.
- **RDM-8.12.** **Length of a version.** A minor version lasts at most five days in total, counted from the day its plan is approved: four days of implementation, then one day of freeze (RDM-8.5); its target date is the end of the freeze. Work goes on every day, weekends included. It MAY ship earlier when every gate passes (RDM-8.2). A theme that does not fit is split across versions when it is planned (RDM-8.1), never shipped half-done (RDM-8.3). This is the common rule of the platform (decision 48 of `ornis`, asked on #348); it is mandatory from 0.6.0, and 0.5.0 ends on the date of the table below. Every later version has an estimated target date in the table below, one every five days and at least one day after the release of each neighbor version it needs (RDM-5); when one date moves, the later ones move with it, the same day, and the change is said on #348 (FLU-12.10).

| Version | Target date |
|---|---|
| 0.4.0 | 2027-01-08 (freeze from 2027-01-01) |
| 0.5.0 | 2026-12-23 (freeze on 2026-12-23; moved from 2027-02-12 on 2026-12-20, RDM-8.12); released as `v0.5.1` on 2026-12-21 |
| 0.6.0 | 2026-12-26 (plan approved by the maintainer on 2026-12-22; freeze on 2026-12-26, RDM-8.12); released as `v0.6.1` on 2026-12-23 |
| 0.7.0 | 2026-12-31 (estimate, RDM-8.12); released on 2026-12-24 |
| 0.8.0 | 2027-01-05 (estimate, RDM-8.12); released on 2026-12-25 |
| 0.9.0 | 2027-01-10 (estimate, RDM-8.12); released on 2026-12-27 |
| 0.10.0 | 2027-01-15 (estimate, RDM-8.12); released on 2027-01-01 |
| 0.11.0 | 2027-01-20 (estimate, RDM-8.12) |
| 0.12.0 | 2027-01-25 (estimate, RDM-8.12) |
| 0.13.0 | 2027-01-30 (estimate, RDM-8.12) |
| 0.14.0 | 2027-02-04 (estimate, RDM-8.12) |
| 0.15.0 | 2027-02-09 (estimate, RDM-8.12) |
| 0.16.0 | 2027-02-14 (estimate, RDM-8.12) |
| 1.0.0 | 2027-02-19 (estimate, RDM-8.12) |

## RDM-9 One form, and the user's data

The common rule of the maintainer for every project of the platform (decision 0134). It is mandatory,
and it wins over any other rule of this specification about earlier forms.

- **RDM-9.1.** **Up to 1.0.0, itself included, there is no backward compatibility, with no exception.** 1.0.0 keeps nothing that exists only for a 0.x version. What is replaced is removed in the same version, and one form remains. Everything that existed for the old form is deleted with it: the code that reads it, its warnings and any converter. No command converts it. Using the old form is an ordinary error, that of any wrong input, which says the file, the line and what to write (ADM-2.11a); no message and no code knows the old form. The user corrects their files by hand, with the release notes, which say what changed and how it is written now (RDM-8.10).
- **RDM-9.2.** **After 1.0.0 there is.** It protects the forms that 1.0.0 publishes, and 1.1.0 is the first version that has to keep them. What is replaced goes on working until the next major version, with a warning that names the new form: what 1.4 replaces works in every 1.x and is deleted in 2.0. Only a major version (X.0.0) removes something, and the removal is announced at least one minor version before it. When that major version arrives, it does as 1.0.0 did: all the old code is deleted, one form remains, and using the old one is the ordinary error of RDM-9.1, which says what to write. The compatibility tests of the major version that ends are deleted with it, and they start again with the forms that X.0.0 publishes.
- **RDM-9.3.** **The user's data is never lost, before and after 1.0.0.** An upgrade passes it from the previous minor version to the new one by itself (ADM-8.3). It is what Accipiter keeps for its user in the durable place and in the seals place: the audit log, the receipts, the history of their keys, the models and the rest that ADM-8.3 names. Accipiter never deletes nor changes it because its form is old. This rule is no exception to RDM-9.1: before 1.0.0 no code reads the form of an earlier version, of stored data either. For that reason, a change of the form in which the user's data is stored needs a decision of the maintainer first, which says how the data of the previous version passes. A session ticket, a cache entry and the status of a request are not the user's data.
- **RDM-9.4.** **What another project reads has a version of its own.** A contract, a schema or the API (CON-1.1, API-1.2) never breaks without a new version of that contract, and never without telling, before the release, the projects that read it, on the request issue of each one or on the board of the platform (FLU-12.10). Up to 1.0.0, and in each major version after it (X.0.0), Accipiter produces and accepts one version of each contract, the new one. For a major version after 1.0.0, the projects that read the contract are told at least one minor version before.

## Fields, configuration and codes

The class `not_implemented` belongs to the ERR-3 table: HTTP 501, gRPC `UNIMPLEMENTED`.

| Code | Rule | Class |
|---|---|---|
| `ACC_NOT_YET_AVAILABLE` | RDM-4.1 | `not_implemented` |

## Test cases

| # | Case | Expected result | Rule |
|---|---|---|---|
| 1 | Requesting an export in 0.3.0 | `ACC_NOT_YET_AVAILABLE`, naming 0.11.0 | RDM-4.1 |
| 2 | Connecting to the MCP door in 0.9.0 | The port does not listen | RDM-4.2 |
| 3 | A query in 0.3.0 with the audit log down | No data leaves | RDM-1.4 |
| 4 | A query in 0.3.0 | Carries a signed receipt | RDM-1.4 |
| 5 | A repeated request in 0.5.0, without the cache | Runs twice; nothing stored | RDM-4.3 |
| 6 | A rule of the scope with no test | CI fails | RDM-3.2 |
| 7 | 1.0.0 receives a request with an Iceberg pin | `ACC_EXD_PIN_KIND_UNSUPPORTED` | RDM-6 |
