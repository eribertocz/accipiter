# Conformance suite

## Purpose

The suite is the executable form of this specification: a rule is implemented when its cases
pass. This file states what a case is, where it lives and how it is written.

## Depends on

[`testing.md`](testing.md), [`../roadmap.md`](../roadmap.md) (RDM-3.2), [`../behavior/errors.md`](../behavior/errors.md) (ERR-3), [`../behavior/audit/records.md`](../behavior/audit/records.md) (AUD-1.4).

## CFS-1 What a case is

- **CFS-1.1.** A conformance case is a TOML data file, not code: it describes a scenario, one or more steps, and what is expected. The suite runner (`accipiter-conformance`) interprets it against a real Accipiter started for the test.
- **CFS-1.2.** Every row of a "Test cases" table of this specification is covered by at least one case of the suite that lists it in `rows`, or by a repository test annotated with it (CFS-4.6). A test named after a rule (CFS-4.2) covers that rule, not the rows of that rule.
- **CFS-1.5.** **Identifier of a row.** A row of a "Test cases" table is identified by the path of its file below `spec/`, `#` and the value of its `#` column: `behavior/audit/chain-and-seals.md#7`. The value is unique in its file and stable: a row is never renumbered, the number of a removed row is never reused, and a new row takes an unused number or the number of the row it follows with a letter (`4a`).
- **CFS-1.3.** A case tests what is observable from outside: responses, codes, headers, fingerprints, audit records and effects on the stores. Never internal state.
- **CFS-1.4.** Case data is invented (TST-1.5).

## CFS-2 Layout

```
conformance/
  fixtures/
    models/<model>/             Menura model, with its security contexts
    data/<set>/                 program that creates the data in DuckLake or ClickHouse
    manifests/                  COPIED from the examples Mergus publishes (TST-3.5)
    identities/<name>.json      identities: issuer, subject, scopes, roles, attributes
    configs/<name>.toml         Accipiter configurations
  cases/<area>/<id>.toml        one case per file
  attacks/<id>.toml             the attack catalog
  parity/<id>.toml              requests repeated through each door
  golden/                       expected documents
```

- **CFS-2.1.** `<area>` is the rule prefix in lower case (`idn`, `rec`, `ses`, …). A prefix that Windows reserves as a file name takes its full word: the area of `CON` is `contract`.
- **CFS-2.2.** The manifests under `fixtures/manifests/` and the Menura suite used by the `fidelity` check are taken from the published releases of those modules, with their version recorded. They are never written or corrected in this repository.

## CFS-3 Case format

```toml
id = "ses-publication-during-session-001"
rules = ["SES-1.3", "SES-6.5"]        # every rule the case covers
since = "0.4.0"                       # first version in which it must pass
config = "default"                    # fixtures/configs/
model = "distribution"                # fixtures/models/
data = "readings-v1"                  # fixtures/data/
clock = "2026-03-01T12:00:00Z"        # injected clock at the start
doors = ["api"]                       # doors it runs through; "all" = those that exist

[[steps]]
id = "open"
as = "analyst-north"                  # fixtures/identities/
call = "open_session"
expect = { status = "ok", save = { ticket = "$.ticket" } }

[[steps]]
id = "before"
as = "analyst-north"
call = "query"
with = { session = "${ticket}", query = { metrics = ["ENERGY"], dimensions = ["ZONE.NAME"] } }
expect = { status = "ok", rows = "before.csv", save = { fp = "$.receipt.result.fingerprint" } }

[[steps]]
id = "publish"
do = "publish_manifest"               # action of the test environment
with = { manifest = "readings-v2" }

[[steps]]
id = "after"
as = "analyst-north"
call = "query"
with = { session = "${ticket}", query = { metrics = ["ENERGY"], dimensions = ["ZONE.NAME"] } }
expect = { status = "ok", fingerprint = "${fp}" }
```

| ID | Rule |
|---|---|
| CFS-3.1 | `rules` lists at least one rule. CI fails if a rule of the version's coverage scope has neither a case nor a test (TST-1.4) |
| CFS-3.2 | A step is a **call** (`call`, a function of the core, which the runner translates to the protocol of each door) or an **environment action** (`do`), from a closed list: `publish_manifest`, `withdraw_manifest`, `advance_clock`, `activate_model`, `stop_service`, `start_service`, `kill_worker` and `alter_object` |
| CFS-3.3 | `expect.status` is `ok` or an exact error code. An error case also checks the class and, where it applies, the HTTP or gRPC status of the ERR-3 table |
| CFS-3.4 | `rows` names a CSV file (RFC 4180, UTF-8) next to the case. It is compared as in Menura: NULLs equal, decimals exactly, floats within the case's tolerance, and row order `any` unless the case says `exact` |
| CFS-3.5 | An expected document (receipt, error, catalog, audit record) is compared after canonical JSON (RFC 8785). Fields that change on every run (identifiers, instants, signatures) are written as `@any` or captured with `save` |
| CFS-3.6 | `expect.audit` checks the audit records the step produced: their number, their purpose, their outcome, and that they hold nothing AUD-1.4 forbids |
| CFS-3.7 | `expect.absent` lists texts that MUST NOT appear in the response, the technical log or the traces of the step (for example an access token, a physical table name or a filter value) |
| CFS-3.8 | A case with `doors: all` runs through every door that exists in the version and MUST give the same values, fingerprint and code through all of them (TST-2.6) |
| CFS-3.9 | A silence case declares two steps, one on something that belongs to another user and one on something nonexistent, and `expect.identical_to` requires their responses to be byte-identical except for the `request_id` (TST-2.5) |
| CFS-3.10 | Cases are independent: each starts with empty stores and its own configuration. The execution order changes no result |
| CFS-3.11 | The clock of a case is the injected one: no case depends on real time or sleeps. Time advances with the action `advance_clock`. The suite runs a build of the same commit whose only difference is that clock, and a test shows that the program that is released has no way to change its own |
| CFS-3.12 | `rows` lists the identifiers of the rows the case covers (CFS-1.5). A case MAY cover rows of several files |

## CFS-4 Coverage

- **CFS-4.1.** The scope of each version is in `spec/coverage/<version>.md` (RDM-3.2). The `rule-coverage` check fails when a rule of the scope is not covered, or when a case cites a rule that does not exist.
- **CFS-4.2.** A behavioral rule is covered by a case of the suite, or by a repository test whose name starts with the identifier in lower case, with `-` and `.` written `_` (`idn_3_7_…` for IDN-3.7, `adm_2_4a_…` for ADM-2.4a). A test framework that requires a fixed prefix, such as `test_`, MAY put it before the identifier. A rule whose behavior the case format can express MUST have a case, from the version that CFS-4.8 states.
- **CFS-4.3.** A rule with no observable behavior of its own (a definition, an architecture or process rule) is listed in `spec/coverage/exempt.md` with its reason and the check or review item that covers it. Only the specification author edits that file.
- **CFS-4.4.** Before 1.0.0, a case whose `since` is later than the version in progress is reported as pending, never as passed or failed.
- **CFS-4.5.** **While a version is in progress.** In a pull request, `rule-coverage` reports the uncovered rules of the version in progress (the version of the workspace `Cargo.toml`) as pending, and fails on a case or a test that cites a rule that does not exist, and on an uncovered rule of an earlier version. The release workflow fails on any uncovered rule of the version it releases (CIN-4.2, RDM-3.2).
- **CFS-4.6.** **Coverage of the rows.** A repository test covers a row with a comment line `Covers: <identifier>[, <identifier>…]` (after `//` in Rust, after `#` in Python), among the comment lines directly above the test's attributes or its definition. The `rule-coverage` check reads these lines and the `rows` of the cases, and fails when one names a row that does not exist.
- **CFS-4.7.** **Which rows are required.** A row is required when its "Rule" column names at least one rule of the coverage scope of a released version or of the version in progress. A row whose rules are all exempt (CFS-4.3) is covered by what covers those rules. The check treats an uncovered required row as CFS-4.5 treats an uncovered rule: pending for the version in progress, failing for an earlier version and at the release of the version in progress. Rows required by versions released before 0.5.0 are reported as pending until 0.5.0 is released, and fail from then on.
- **CFS-4.8.** **The runner and the cases.** The suite runner and the first cases enter in 0.11.0 (decision 0138). From 0.11.0, each rule of a version that the case format can express has a case (CFS-4.2). The cases of the rules of 0.2.0 to 0.10.0 that the format can express are written by 0.15.0, so that the engineering review of 1.0.0 finds the suite run black-box against the release binary (RDM-3.3).

## CFS-5 Expected documents

- **CFS-5.1.** An expected document is written by the pull request that adds the case. Changing an existing one requires a pull request that touches only expected documents and explains, one by one, why each changes. When what changes it is a rule that an issue implements, as with the algorithm of the fingerprint, it changes in the pull request of that issue, which explains it in the same way: apart, one of the two would fail its checks.
- **CFS-5.2.** CI never regenerates expected documents.

## CFS-6 Running the suite

- **CFS-6.1.** `just conformance` starts the test services (identity providers, object storage, ClickHouse) in containers of pinned versions, runs every case and stops them.
- **CFS-6.2.** `just conformance <id>` runs one case. An implementer runs those of the issue before every push.
- **CFS-6.3.** The suite report lists every case with its outcome and the rules it covers, and is the basis of each version's traceability table (TST-1.4).

## Test cases

| # | Case | Expected result | Rule |
|---|---|---|---|
| 1 | A case citing a rule that does not exist | CI fails | CFS-4.1 |
| 2 | A rule of the scope with neither case nor test | CI fails | CFS-3.1 |
| 2a | A required row of a released version with neither a case nor a `Covers:` line, after the release of 0.5.0 | CI fails | CFS-1.2, CFS-4.7 |
| 2b | A `Covers:` line or a case naming `behavior/audit/records.md#99`, which does not exist | CI fails | CFS-4.6 |
| 2c | A required row of the version in progress with no coverage, in a pull request | Reported as pending; CI passes | CFS-4.7 |
| 2d | A test named `aud_6_3_…` without a `Covers:` line | Covers AUD-6.3; covers none of its rows | CFS-1.2 |
| 3 | Two runs of the suite in different order | Same results | CFS-3.10 |
| 4 | A pull request that changes an expected document together with code | The review blocks it, unless a rule of its issue changes that document | CFS-5.1 |
| 5 | A test manifest written by hand in this repository | The provenance check fails | CFS-2.2 |
