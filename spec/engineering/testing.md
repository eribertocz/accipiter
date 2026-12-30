# Testing

## Purpose

The rules every test follows, the twelve kinds of test, and the real systems tests run against.

## Depends on

[`conformance-suite.md`](conformance-suite.md), [`performance.md`](performance.md), [`../behavior/identity/attack-catalog.md`](../behavior/identity/attack-catalog.md), [`../behavior/admin/operations.md`](../behavior/admin/operations.md) (ADM-8.3).

## TST-1 Rules of the tests

- **TST-1.1.** Every rule is covered as CFS-4 states: by a case, by a test whose name starts with its identifier (CFS-4.2), or by its entry in `spec/coverage/exempt.md` (CFS-4.3). The check `rule-coverage` enforces it. The order of the work, test first, is ENG-5.2.
- **TST-1.2.** Every row of a "Test cases" table is covered as CFS-1.2 states.
- **TST-1.3.** No test is weakened, skipped or disabled to make it pass.
- **TST-1.4.** A version is released only with every test green, and it publishes its traceability table: each rule with the tests that cover it. The `rule-coverage` check enforces it (CFS-4.1, CFS-4.5).
- **TST-1.5.** Test data is invented. Real company data and personal data are never used.
- **TST-1.6.** Changes to identity, permissions, audit log, signing and encryption are reviewed by someone other than their author.

## TST-2 The twelve kinds

| # | Kind | Rule |
|---|---|---|
| 1 | By rule | **TST-2.1.** TST-1.1 |
| 2 | Contracts | **TST-2.2.** Every example document meets its schema, and every schema rejects an example made invalid field by field |
| 3 | Security | **TST-2.3.** Every required row of the threat model (`architecture/threat-model.md`) and of the identity attack catalog (THR-2.1) |
| 4 | Isolation | **TST-2.4.** For every pair of permission profiles of TST-2.4a: neither receives a result, a cache entry, a job, a page or a receipt of the other. Each of these joins the test in the version that delivers it: results, receipts and session tickets from 0.5.0, cache entries from 0.8.0, jobs and pages from 0.11.0 |
| 5 | Silence | **TST-2.5.** For every function that returns an object by identifier: the response to "someone else's" and to "nonexistent" is byte-identical, except for the `request_id`. The functions are every route of `doors/api/openapi.yaml` that takes an identifier in its path or a session ticket, read from that file by the test, so that a new route joins the test without being listed. The two levels of a receipt whose scope gives the receipts of every identity, `full` and `technical` (RCP-6.4, RCP-6.5), hide nothing from who holds that scope: there the test checks that the holder receives the object, and that both answers are byte-identical for a profile without the scope |
| 6 | Parity | **TST-2.6.** The parity requests give, through the three doors, the same values, the same fingerprint and the same rejection code |
| 7 | Fidelity | **TST-2.7.** EXD-8 and EXC-7.2 |
| 8 | Consistency | **TST-2.8.** Publications during sessions and a defective publication (SES-6); from 0.8.0, also a withdrawn publication (SES-6.8) |
| 9 | Reproduction | **TST-2.9.** A repeat gives the same fingerprint; a receipt verifies with third-party tools; an altered audit log is detected |
| 10 | Limits and fairness | **TST-2.10.** Every limit is exceeded on purpose; a full lane does not delay another |
| 11 | Injected failures | **TST-2.11.** One at a time and under load, these are interrupted: a worker process, the audit log, the seals place, each data store, the work storage, an issuer and a whole replica. Accipiter reacts as the corresponding rule states |
| 12 | Performance | **TST-2.12.** OPS-7.1 |

- **TST-2.4a.** **Permission profiles of the suite.** The isolation and silence tests use these profiles over the model and data of the conformance suite, all issued by the test issuer except the reader of a second issuer, whose tokens come from a second declared issuer with a key the test holds, validated by the real validator: two readers with the same role and different values of the attribute that row policies read; a reader without access to one dataset; a reader of a second issuer with the same `sub` as the first reader; an auditor (`accipiter:audit`); an operator (`accipiter:operate`).
- **TST-2.10a.** **The load test.** From 0.9.0, the scheduled check `load` (CIN-2.7) puts the release binary under load with requests, users and data generated from fixed parameters (ENG-7.2): first the lane `screen` alone; then the same requests while many users fill the lane `agents` and one user queues a hundred requests in `screen`. It passes when no request of `screen` waited for a process of another lane, no user waited more turns than LIM-5.3 allows, nothing was answered with an error other than those the limits give, and every request has its records and its receipt. The 50th and 99th percentiles of each lane, with and without load, are published as an artifact of the run; until 0.15.0 fixes the targets with data (OPS-7), a time alone never fails it, because a shared runner measures itself.
- **TST-2.13.** **Garbage requests.** Generated, malformed inputs reach each door through the nightly job of CIN-2.2. None may stop a process, produce `ACC_INTERNAL`, or return anything beyond a success or an error with a code. The targets of the version: the whole handling of an HTTP request by the API door, in process, with the core over test implementations of its interfaces; the parsing of an access token (IDN-3); the parsing of a session ticket (SES-2); the parsing of a Mergus manifest (SES-6). Each door that enters later adds its own target in its version (MCP from 0.10.0, SQL from 0.14.0).
- **TST-2.8a.** **The consistency suite.** The consistency gate (RDM-3) is the cases of TST-2.8 in the "Test cases" table below. They run against the real object storage of TST-3.6, which holds both the Mergus catalog (`[mergus]`) and Accipiter's durable place, with the real `DuckDB` worker processes reading local `DuckLake` data the test creates, and the components of a replica wired as in production; each replica reads the pointer with its own injected clock, which the test advances to trigger each read (SES-6.1). Every row of a publication's data carries a value that names that publication, so a test can tell which publication each row came from. Manifests derive from the examples Mergus publishes (TST-3.5). The suite runs with the other object storage tests; without the server it skips with one clear line, or fails when `CI` is set.
- **TST-2.14.** **Upgrade between versions.** Before version N+1 is released, the test of ADM-8.3 runs. It obtains N as the release binary of `vN` for the platform it runs on, downloaded from this repository's GitHub release, and checks its SHA-256 against the release's `SHA256SUMS` (CIN-4.3) before running it; a mismatch fails the test, and an unreachable release skips it with one clear line, or fails it when `CI` is set. It never builds N from source and never commits the binary. It writes data with N against the real stores of TST-3.6, stops N, and N+1 reads it. From 1.0.0, replicas of N and N+1 of the same major version also run at once, and each reads what the other writes; a new major version deletes the tests of the one before and starts them again (RDM-9.2).

## TST-3 What tests run against

- **TST-3.1.** Real DuckDB and ClickHouse, at the exact pinned versions.
- **TST-3.2.** Identity: Accipiter's own test issuer and two real providers. The first is Keycloak. The second MUST be of another product family, so tests do not depend on the particularities of one. The two are Keycloak, at a version with DPoP (26.4 or later), and Ory Hydra (version 2), each pinned by image digest and run as a service container in CI, with an invented realm or client set created by the test itself. The attack-catalog rows that depend on an issuer's real tokens and keys (signature, keys, rotation, audience, scopes, roles, machine clients) run against both; DPoP (IDN-10.3) runs against Keycloak, the one of the two that issues DPoP-bound tokens. Hydra carries the roles claim through its token hook, which sets the claims of the access token in `session.access_token` **[Verified: Ory Hydra documentation, "Customize claims with a webhook", 2026-12-20]**.
- **TST-3.3.** SQL door: the official ADBC Flight SQL driver, from Python. MCP door: a client built with a tier 1 official SDK, and the official conformance suite at a pinned version, with the server scenarios of `2026-07-28` that a server with tools alone can run: `server-stateless`, `tools-list`, `caching`, `dns-rebinding-protection` and `http-header-validation`. The others need resources, prompts, requests for input or invented test tools, which this door does not offer (MCP-1.3, MCP-2.3). A check inside those five that needs an invented tool, or the prompts or resources that this door does not offer, is in the file of expected failures of the suite, with its reason; the suite fails if one of them passes. The suite sends no token: a local proxy of the test adds it.
- **TST-3.4.** Menura: every version Accipiter declares it supports.
- **TST-3.5.** Mergus: the example manifests Mergus itself publishes. Accipiter writes no manifest examples of its own, so a format change in Mergus fails Accipiter's tests. Upstream test data (the Mergus manifest schema and examples, the Menura conformance cases) is fetched by git at the commit Accipiter pins (Mergus `c0279481571c0c95d87bc5159cd49ab878b48c78`, release v0.7.0, from 0.4.0, and `9989f3944adb52786f3e6400269cd0a18324c770`, release v0.8.0, from 0.6.0, and `18500eee8b6f0ca7aefe2bed6f863f5e76606696`, release v0.9.1, from 0.9.0; Menura, the TEC-3 commit) into the ignored directory `target/upstream/<project>/<commit>/`, and the fetched commit is verified; it is never committed into Accipiter. A test that needs it skips with one clear line when it is absent, and fails instead when `CI` is set. The Mergus examples point to object stores no test can serve, so they are used only by the tests of adopting a publication (reading, validating and building the catalog state, SES-6.2); an end-to-end read builds the publication its executor reads by hand in the test, with data the test creates, as the request-path tests of 0.3.0 do. Data built by hand proves only what its author believed about Mergus (decision 0126), so it is never the only proof of a read (TST-3.5a).
- **TST-3.5a.** **A real publication.** The repository holds one small project published by the `mergus` program itself, at the commit of TST-3.5, as test data: its sources, its gold zone as the program left it (catalog documents, manifest and pointer, DuckLake metadata and data files) and a text that states the commit, the commands and the versions used. It is at most 5 MB, with invented data (TST-3.1), and holds at least: two plain tables; a table partitioned by day, published twice, whose periods have different versions; a summary of it; and a table with a personal column. What the pinned version of Mergus cannot write is left out, its text says which and why, and a test covers it with data it builds, until the pin moves to a version that can; v0.8.0 cannot publish a summary, nor give two versions to the periods of one table (#496), and neither can v0.9.1. No file of the gold zone is edited by hand. A path in it that depends on the folder is replaced when the test copies it, and only that. An end-to-end test on the four platforms adopts it and queries it through the API with the model over it: every table, `COUNT(*)` alone, a join, the summary, the receipt and the masking of the personal column. When the pin of TST-3.5 moves to another version of Mergus, the project is published again with that version in the same pull request.
- **TST-3.6.** Object storage: a real S3-compatible implementation, not an in-memory fake, for the conditional-write and lock tests.

## Test cases

| # | Case | Expected result | Rule |
|---|---|---|---|
| 13 | A rule with no test | CI fails | TST-1.4 |
| 13a | Every pair of profiles of TST-2.4a, each running the same queries, sessions included | Neither result, receipt nor ticket of one is accepted by or delivered to the other | TST-2.4, TST-2.4a |
| 13b | Each route of TST-2.5, asked for an object of another profile and for one that does not exist | Byte-identical answers except `request_id` | TST-2.5 |
| 14 | A nightly run of every target, 10 minutes each | No crash, no time-out, no `ACC_INTERNAL` | TST-2.13 |
| 15 | A session is opened on publication P1; P2 is published and adopted at the next read of the pointer | A request with the ticket returns only rows of P1 and its receipt names P1; a request without a ticket returns only rows of P2 | TST-2.8 |
| 16 | As case 15, with the ticket sent to a second replica that started after the pointer moved to P2 and never served P1 | Only rows of P1; the receipt names P1 | TST-2.8 |
| 17 | Requests without a ticket run without pause on two replicas while the pointer moves from P1 to P2 | Every answer holds rows of one publication only, and its receipt names that publication | TST-2.8 |
| 18 | P1 is adopted and a session is open; P2's manifest fails its contract | P2 is not adopted; requests with and without the ticket return only rows of P1; exactly one alarm `publication_rejected` and one `system` audit record; a valid P3 is adopted at the following read | TST-2.8 |
| 19 | P1 is adopted; P2 is valid but the active model is not valid against its catalog state | P2 is not adopted; requests return only rows of P1; exactly one alarm `model_incompatible` | TST-2.8 |
| 20 | A session is opened on P1, P2 is adopted, then the replica restarts | After the restart, a request with the ticket returns only rows of P1 | TST-2.8 |

## Open verification

