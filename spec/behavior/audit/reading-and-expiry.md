# Audit log: reading, verification and expiry

## Purpose

Who may read the audit log and what they receive, how its integrity is verified, and how records
expire without breaking the chain.

## Depends on

[`records.md`](records.md), [`chain-and-seals.md`](chain-and-seals.md) (AUD-6, AUD-7), [`../admin/repeat.md`](../admin/repeat.md).

## AUD-8 Reading and verification

- **AUD-8.1.** **Search** requires `accipiter:audit`. It allows filtering by time range (mandatory), user, kind, door, metric, status and error code. It returns only the clear-text part, in pages.
- **AUD-8.1a.** **Request and answer of Search.** The request is a JSON object. `from` and `to` are RFC 3339 instants, both required, `from` before `to`; otherwise `ACC_AUD_RANGE_REQUIRED`. The optional filters are: `issuer_id` and `subject`, given together; `kind`, one of AUD-2.1; `door`; `metric`, which a record matches when it is among its `asked.metrics`; `status`, one of `ok`, `error` and `cancelled`; and `code`, an error code. Two more fields are optional: `limit`, from 1 to 500, 100 when absent **[Default]**; and `cursor`, the `next_cursor` of a previous answer to the same filters. An unknown member, a value of the wrong type or outside its list, `issuer_id` without `subject` or the reverse, and a cursor that this replica cannot read or that was given for other filters, all answer `ACC_AUD_SEARCH_INVALID`. A record matches when its `time` is in [`from`, `to`) and it meets every filter given. The answer is `200` with `{"records": [...], "next_cursor": ...}`. `records` holds up to `limit` records, ordered by `time`, then `chain_id`, then `seq`, each in the form of `contracts/audit-record.md` without `sealed`. `next_cursor` is an opaque string when more records match, and `null` otherwise. The cursor names the filters and the last record delivered, so that pages neither repeat nor skip a record. Before the answer, the `audit_read` record of AUD-2.4 is written, with `asked.action = "searchAudit"` and the filters in `asked.filter`, the cursor excluded.
- **AUD-8.2.** **My queries** requires `accipiter:query`. It returns only the `request` records of the identity that asks, with a subset of fields: instant, session, metrics and dimensions, status, error code, rows, whether it came from the cache, and receipt identifier.
- **AUD-8.2a.** **Request and answer of My queries.** `GET /v1/audit/mine` takes the query parameters `from` and `to`, required as in AUD-8.1a, and `limit` and `cursor` as in AUD-8.1a; an invalid value answers `ACC_AUD_SEARCH_INVALID`; an undeclared parameter answers `ACC_API_UNKNOWN_PARAMETER` first (API-2.5). It returns the end records of kind `request` whose `identity.issuer_id` and `identity.subject` are those of the token that asks, as `{"queries": [...], "next_cursor": ...}`. Each entry holds `time`, `session_id`, `metrics` and `dimensions` (from `asked` of the start record with the same `request_id` in the same chain, since an end record holds no `asked`, AUD-3.5), `status`, `code`, `rows` and `cache` (from `outcome`), and `receipt_id`, in the order of AUD-8.1a; a member the records do not have is absent; when the start record is not found (expired, AUD-9), `metrics` and `dimensions` are absent. The `audit_read` record of AUD-2.4 is written first, with `asked.action = "myQueries"`.
- **AUD-8.3.** **Verify** requires `accipiter:audit`. For a time range it checks: the hash of each record; the chaining; the continuity of the sequence numbers; the signature of each seal; the chaining of the seals; and that each seal matches the chain. It returns "intact" or the first discrepancy, with its chain and its sequence number.
- **AUD-8.4.** Verification also exists as a local command (`accipiter audit verify`), which can run with only the public seal keys, without a running Accipiter.
- **AUD-8.3a.** **Request and answer of Verify.** The request is a JSON object of two required RFC 3339 instants, `from` before `to`; otherwise `ACC_AUD_RANGE_REQUIRED`. It covers each chain with a record whose instant is in the range, from its first record, or its latest summary (AUD-9.10), to its last, and each seal whose `time` is in the range or that covers one of them. Groups and single records are read as in AUD-6.5. Checks, in order; the first failure is the answer: each record's hash (`record_hash`), then its `prev_hash` (`chaining`), consecutive sequence numbers (`sequence_gap`), each seal's signature with its key (`seal_signature`), then its `prev_seal_hash` (`seal_chaining`), when `[storage.seals_copy]` is declared each seal against its copy (`seal_copy_mismatch`: their bytes differ; `seal_copy_missing`: one of the two lacks a seal older than one `audit.seal_interval_seconds` by the reader's clock, and a seal missing from the seals place is then read from the copy), and for each chain of a seal, a record with its `seq` and `hash` (`seal_mismatch`, also when the chain ends before that `seq`). The answer is `200` with `{"status": "intact", "open_chains": [...]}` or `{"status": "broken", "code": "ACC_AUD_INTEGRITY_BROKEN", "discrepancy": {"kind": ..., "chain_id": ..., "seq": ..., "seal_seq": ...}, "open_chains": [...]}`, `discrepancy` holding `chain_id` and `seq` for a record, `seal_seq` for a seal. `open_chains`, ascending, are the chains without a final record (AUD-6.4), as a running replica's is: no discrepancy. `broken` raises the alarm `audit_integrity_broken`; the read is recorded first (AUD-2.4). The answer also holds `timestamps`, `{"invalid": [...], "missing": [...]}` of entries `{"seal_seq", "service"}` (the `<service>` of the `.tsr` name, AUD-7.5) sorted by both: `invalid`, stored time stamps refused by AUD-7.7, its clock condition aside; `missing`, each seal of the range and service of `[[audit.timestamps]]` without one. Neither changes `status`.
- **AUD-8.3b.** **Public seal keys.** At start, a replica writes the public key of its seal signing key to the seals place as `seal-keys/<kid>.json`, where `<kid>` is the 64 hexadecimal digits of AUD-7.1a, only if absent: an RFC 8037 JWK (`kty = "OKP"`, `crv = "Ed25519"`, `x`) with `kid` as in AUD-7.1a. Keys are never deleted, so seals signed before a rotation (ADM-7.3) still verify. Verify through the API reads the keys from there; a seal whose `kid` has no key there is `seal_signature`.
- **AUD-8.4a.** **The command.** `accipiter audit verify --config <file> --keys <file> --from <instant> --to <instant>`. `--config` is the configuration of the installation, read only for its durable and seals places, the copy of its seals (OPS-2.12), its time-stamp services (AUD-7.5) and its secrets directory (ADM-1.5); `--keys` is a JSON Web Key Set of the public seal keys the operator trusts, kept apart from the installation, for example copied from `seal-keys/` when the installation was set up. The keys of the seals place are never trusted by the command: someone able to rewrite the chain and the seals could also add a key there. It runs the checks of AUD-8.3a and prints one line `intact` and exits with status 0, or one line `ACC_AUD_INTEGRITY_BROKEN: <kind> <chain_id> <seq>` (or `<kind> seal <seal_seq>` for a seal) and exits with status 1; before either, one line `open <chain_id>` per open chain, then one line `timestamp_invalid <seal_seq> <service>` and one line `timestamp_missing <seal_seq> <service>` per entry of `timestamps`, in that order; they do not change the exit status. A place that cannot be read prints `ACC_AUD_UNAVAILABLE` and exits with status 1. A missing or invalid option follows ADM-2.13. It writes nothing.
- **AUD-8.5.** **Usage statistics** requires `accipiter:operate` or `accipiter:admin`. It delivers counts per metric, dimension, door and day. It contains no identities.
- **AUD-8.5a.** **Request and answer of Usage statistics.** `GET /v1/usage` takes the query parameters `from` and `to`, two UTC days (`YYYY-MM-DD`), both included, `from` not after `to`, at most 92 days apart **[Default]**. If they are missing or invalid, the answer is `ACC_AUD_RANGE_REQUIRED`. It counts the end records of kind `request` in those days and answers `200` with `{"metrics": [...], "dimensions": [...]}`. Each entry is `{"day", "door", "name", "requests", "errors"}`: `requests` counts the end records whose start record (the same `request_id` in the same chain) asked for that metric or dimension, named by its reference as `describe` of Menura writes it and never by the alias of the request, and `errors` those among them with `outcome.status = "error"`. Entries are sorted by `day`, `door` and `name`, and an entry with no requests is absent. No identity, session or filter value appears. An end record whose start record is not found (expired, AUD-9) counts for no name. The `audit_read` record of AUD-2.4 is written first, with `asked.action = "usage"`.
- **AUD-8.6.** **Forwarding to the security system.** If `[audit.forward]` is configured, each record is forwarded in its clear-text part, after it is confirmed in the audit log, as an OpenTelemetry log record (OPS-5.6). A forwarding failure does not stop Accipiter or delay any request: it is retried and an alarm is recorded.
- **AUD-8.7.** **Format of a forwarded record.** Each record is one OTLP log record, sent over HTTP with a protobuf body to `<audit.forward.otlp_endpoint>/v1/logs` (an HTTPS address; HTTP only in development mode). This endpoint is distinct from `telemetry.otlp_endpoint`, and the two streams are never mixed.
  - `event_name` is `accipiter.audit.record`; `severity_number` is `INFO`; `time_unix_nano` is the instant of the record.
  - `body` is the clear-text part, as a string holding the JSON that Search returns for it (AUD-8.1).
  - Attributes: `accipiter.audit.chain_id`, `accipiter.audit.seq`, `accipiter.audit.category` and `accipiter.audit.hash`.
  - Resource attributes: `service.name` = `accipiter`, `service.version` and `service.instance.id`, the `chain_id` of the running replica (AUD-3.5).
  - The sealed part, data values, tokens and tickets are never sent (OPS-5.2).
  - If `[audit.forward].authorization` names a secret, its value is sent as the `Authorization` header; it is never logged.
- **AUD-8.8.** **Order and delivery.** Records of one chain are sent in the order of their sequence numbers, at least once. A receiver removes duplicates by (`chain_id`, `seq`). Each replica forwards its own chain and every other chain present in the durable place when it starts, up to that chain's last record, so the records of an earlier start leave too. The last sequence number the receiver accepted for a chain is kept in the durable place at `audit-forward/<chain_id>.json`, as `{"chain_id": <chain_id>, "seq": <seq>}` in RFC 8785 canonical form, written after each accepted batch: created only if absent and replaced only if unchanged (OPS-2.3), and never moved to a lower `seq`. A replica sends from the record after that one. Several replicas may send the same record; the receiver removes the duplicates. A batch holds at most 512 records **[Default]**.
- **AUD-8.9.** **Failure.** A rejected or unanswered batch is retried with a delay that doubles from 1 second up to 60 seconds **[Default]**. After 5 minutes **[Default]** without an accepted batch, counted from the first failure after the last accepted batch, the alarm `audit_forward_failed` is raised, and it closes when a batch is accepted again. Both are recorded as OPS-5.7 says. Records not yet forwarded stay in the audit log. They are sent once the receiver answers, unless their period has expired first (AUD-9.2); a gap of that kind is reported in the alarm's detail, with its chain and sequence numbers.

## AUD-9 Expiry

- **AUD-9.1.** The retention period is declared in the configuration. Before 0.6.0 it is mandatory; from 0.6.0 its default is five years (ADM-10.12), and the start-up log names it when it was not declared.
- **AUD-9.2.** Deletion is by whole periods. When a period expires, its records are removed and **its period key is destroyed**.
- **AUD-9.3.** Of each chain, for each deleted period, a summary is kept: `chain_id`, first and last sequence number, and the hash of the last record. With it, verification checks that what is kept continues what was deleted.
- **AUD-9.4.** Seals are not deleted.
- **AUD-9.5.** The deletion is recorded as a `system` event, with the periods removed.
- **AUD-9.6.** The models that were active are kept for at least the same period, because without them a query cannot be repeated (`admin/repeat.md`). Manifests and catalog documents need not be copied: Mergus never deletes them (MG-REQ-0257).
- **AUD-9.7.** **When a period expires.** A period is the UTC day of AUD-5.1. Day `D` expires when `D` plus `audit.retention_days` is before the current UTC day of the injected clock. Each replica checks at start and then every hour. It works on the oldest expired day that still has a period key or a group, one day at a time, in ascending order.
- **AUD-9.8.** **One replica per day.** Before working on day `D`, a replica claims it by writing `audit-expiry/<D>.json` to the durable place, "only if absent" (OPS-2.3). The claim holds `period`, the replica's `chain_id` and `time`. A claim younger than one hour **[Default]** that names another replica is left alone. An older claim is taken over with "only if unchanged". When the work ends, the claim is rewritten with `done: true`, and a day with a finished claim is never worked on again.
- **AUD-9.9.** **The work, in order.** All deletes use the credential of `[storage.durable_expiry]` (OPS-2.2). On a local directory (OPS-2.8) there is no credential, and the process deletes as it writes.
  1. For each chain under `audit/`, the groups whose last record has a `time` on or before `D` are found. A group whose records span two days goes with the day of its last record.
  2. Of each such chain, one summary (AUD-9.3) is written "only if absent" at `audit-summaries/<chain_id>/<D>.json`, as the RFC 8785 canonical form of `{"chain_id", "period", "first_seq", "last_seq", "last_hash"}`. It covers the records of those groups.
  3. Those groups are deleted, in ascending order.
  4. `audit-keys/<D>.json` is deleted (AUD-9.2).
  5. The `system` record of AUD-9.5 is written in the replica's own chain, with `asked.action = "audit_expired"` and `asked.periods`, the list of days removed.

  A failure at any step stops the work. The next hourly check resumes it from step 1, and every step can run again without harm. If a day has waited more than 24 hours **[Default]** since it expired and its work has not ended, the alarm `audit_expiry_failed` is raised. It closes when the work of that day ends. If `[storage.durable_expiry]` is missing on object storage, no expiry runs and that alarm is raised.
- **AUD-9.10.** **Verification after expiry.** Verification (AUD-8.3a) starts each chain at its latest summary. The first kept record must carry `seq` = `last_seq` + 1 and `prev_hash` = `last_hash`; otherwise the discrepancy is `chaining`. A seal whose chain position lies inside a deleted day is not checked against records (AUD-9.4).

## Fields, configuration and codes

| Code | Rule | Class |
|---|---|---|
| `ACC_AUD_RANGE_REQUIRED` | AUD-8.1 | `invalid_request` |
| `ACC_AUD_SEARCH_INVALID` | AUD-8.1a, AUD-8.2a | `invalid_request` |
| `ACC_AUD_RANGE_EXPIRED` | AUD-9.2 | `gone` |
| `ACC_AUD_INTEGRITY_BROKEN` | AUD-8.3 | Result of verifying, and alarm |

## Test cases

| # | Case | Expected result | Rule |
|---|---|---|---|
| 1 | One character of a record is altered in the store | Verification points at that record | AUD-8.3 |
| 2 | An intermediate record is deleted | Verification points at the gap in the sequence | AUD-8.3 |
| 3 | The last records of a chain are deleted | Verification detects it through the last seal | AUD-8.3 |
| 4 | Verification without a running Accipiter | Works with the public keys | AUD-8.4 |
| 3a | Search with `kind = request`, `limit = 2`, over five matching records | Pages of 2, 2 and 1 in order of `time`, `chain_id`, `seq`; the last `next_cursor` is `null`; no `sealed`; one `audit_read` record per page | AUD-8.1a, AUD-2.4 |
| 3b | Search with `issuer_id` and no `subject`, or with a cursor of other filters | `ACC_AUD_SEARCH_INVALID` | AUD-8.1a |
| 3c | My queries of a user who made three queries, while another user made two | Three entries, only the fields of AUD-8.2a | AUD-8.2a |
| 3d | Usage over two days with queries on two doors | One entry per day, door and name; no identity | AUD-8.5a |
| 4a | Verify over a range with one altered record | `status = broken`, `kind = record_hash`, its `chain_id` and `seq`; alarm `audit_integrity_broken`; an `audit_read` record | AUD-8.3a |
| 4b | Verify while a replica is running | `intact`; that replica's chain in `open_chains` | AUD-8.3a, AUD-6.4 |
| 4c | A seal whose `kid` is not in `seal-keys/` | `kind = seal_signature` with its `seal_seq` | AUD-8.3b |
| 4d | `accipiter audit verify` with a key set that lacks the seal key, while the seals place has a key added by someone else | `ACC_AUD_INTEGRITY_BROKEN: seal_signature seal <n>`; status 1 | AUD-8.4a |
| 4e | `accipiter audit verify` over an intact range | `intact`; status 0 | AUD-8.4a |
| 5 | "My queries" | Only one's own | AUD-8.2 |
| 6 | A period expires | Its records are removed; its key is destroyed; verification of the rest stays intact | AUD-9.2, AUD-9.3 |
| 7 | An attempt to repeat a query of an expired period | `ACC_AUD_RANGE_EXPIRED` | AUD-9.2 |
| 8 | Start-up without `retention_days` | Accipiter does not start | AUD-9.1 |
| 9 | The external security system is down | Accipiter keeps serving; alarm | AUD-8.6 |
| 10 | Usage statistics | No identities | AUD-8.5 |
| 11 | A `request` record forwarded to a test OTLP receiver | One log record whose `body` equals the record's Search JSON, with the four attributes and no sealed field | AUD-8.7 |
| 12 | The receiver stops for 10 minutes, then returns | Accipiter keeps serving. The alarm opens after 5 minutes, every record is then sent in order, and the alarm closes | AUD-8.9, AUD-8.8 |
| 13 | The replica restarts while records are waiting to be forwarded | No record is lost. Those sent again carry the same (`chain_id`, `seq`) | AUD-8.8 |
| 14 | A secret named in `authorization` | Sent as the `Authorization` header; absent from every log and trace | AUD-8.7 |
| 15 | `retention_days = 1`, records on days 1 to 3, the clock moved to day 4 | Days 1 and 2 removed in order; one summary per chain and day; their period keys gone; one `system` record `audit_expired`; day 3 kept | AUD-9.7, AUD-9.9 |
| 16 | Two replicas check the same expired day at once | One claim, one summary per chain, no group deleted twice | AUD-9.8 |
| 17 | Expiry interrupted after step 3, then the next hourly check | It resumes; the period key is deleted; the `system` record is written once | AUD-9.9 |
| 18 | Verify after an expiry | `intact`; the first kept record continues the summary | AUD-9.10 |
| 19 | Object storage without `[storage.durable_expiry]` and an expired day | Nothing deleted; alarm `audit_expiry_failed` | AUD-9.9 |
| 20 | Verify with two declared time-stamp services, seal 3 without the `.tsr` of `tsa-b` and the `.tsr` of `tsa-a` for seal 4 changed | `intact`; `timestamps` = `{"invalid": [{"seal_seq": 4, "service": "tsa-a"}], "missing": [{"seal_seq": 3, "service": "tsa-b"}]}`; the command prints `timestamp_invalid 4 tsa-a` then `timestamp_missing 3 tsa-b` and exits 0 | AUD-8.3a, AUD-8.4a, AUD-7.8 |
| 21 | Verify with one byte of seal 2 changed in the copy | `broken`, `seal_copy_mismatch`, `seal_seq` 2 | AUD-8.3a, OPS-2.12 |
