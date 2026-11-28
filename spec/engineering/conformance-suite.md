# Conformance suite

## Purpose

The suite is the executable form of this specification: a rule is implemented when its cases
pass. This file states what a case is, where it lives and how it is written.

## Depends on

[`testing.md`](testing.md), [`../roadmap.md`](../roadmap.md) (RDM-3.2), [`../behavior/errors.md`](../behavior/errors.md) (ERR-3), [`../behavior/audit/records.md`](../behavior/audit/records.md) (AUD-1.4).

## CFS-1 What a case is

- **CFS-1.1.** A conformance case is a TOML data file, not code: it describes a scenario, one or more steps, and what is expected. The suite runner (`accipiter-conformance`) interprets it against a real Accipiter started for the test.
- **CFS-1.2.** Every row of a "Test cases" table of this specification is at least one case of the suite, or a repository test that carries its rule in its name (CFS-4.2).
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
| CFS-3.11 | The clock of a case is the injected one: no case depends on real time or sleeps. Time advances with the action `advance_clock` |

## CFS-4 Coverage

- **CFS-4.1.** The scope of each version is in `spec/coverage/<version>.md` (RDM-3.2). The `rule-coverage` check fails when a rule of the scope is not covered, or when a case cites a rule that does not exist.
- **CFS-4.2.** A behavioral rule is covered by a case of the suite, or by a repository test whose name starts with the identifier in lower case, with `-` and `.` written `_` (`idn_3_7_…` for IDN-3.7, `adm_2_4a_…` for ADM-2.4a). A test framework that requires a fixed prefix, such as `test_`, MAY put it before the identifier. A rule whose behavior the case format can express MUST have a case.
- **CFS-4.3.** A rule with no observable behavior of its own (a definition, an architecture or process rule) is listed in `spec/coverage/exempt.md` with its reason and the check or review item that covers it. Only the specification author edits that file.
- **CFS-4.4.** Before 1.0.0, a case whose `since` is later than the version in progress is reported as pending, never as passed or failed.
- **CFS-4.5.** **While a version is in progress.** In a pull request, `rule-coverage` reports the uncovered rules of the version in progress (the version of the workspace `Cargo.toml`) as pending, and fails on a case or a test that cites a rule that does not exist, and on an uncovered rule of an earlier version. The release workflow fails on any uncovered rule of the version it releases (CIN-4.2, RDM-3.2).

## CFS-5 Expected documents

- **CFS-5.1.** An expected document is written by the pull request that adds the case. Changing an existing one requires a pull request that touches only expected documents and explains, one by one, why each changes.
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
| 3 | Two runs of the suite in different order | Same results | CFS-3.10 |
| 4 | A pull request that changes an expected document together with code | The review blocks it | CFS-5.1 |
| 5 | A test manifest written by hand in this repository | The provenance check fails | CFS-2.2 |
