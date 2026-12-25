# Audit log: principles and records

## Purpose

What the audit log is for, what is recorded in it and what an audit record of a request holds.
The chain, the seals, the encrypted part, reading and expiry are in the other files of this
folder.

## Depends on

[`../request-path.md`](../request-path.md) (REC-11), [`personal-data.md`](personal-data.md) (AUD-4), [`chain-and-seals.md`](chain-and-seals.md) (AUD-5), [`reading-and-expiry.md`](reading-and-expiry.md) (AUD-9), [`../../contracts/audit-record.md`](../../contracts/audit-record.md).

Standards this folder relies on:

| Standard | For |
|---|---|
| RFC 8785 (canonical JSON) | Single form of each record before its hash is computed |
| SHA-256 (FIPS 180-4) | Hash of each record and chaining |
| Ed25519 (RFC 8032) | Signature of the seals |
| RFC 3161 (optional) | Third-party timestamp over each seal |

## AUD-1 Principles

- **AUD-1.1.** No record, no response. No data leaves Accipiter before its start record is confirmed by the durable store (REC-11.2).
- **AUD-1.2.** If the durable store of the audit log is unavailable, Accipiter stops serving data and administration requests, answers `ACC_AUD_UNAVAILABLE` and declares itself not ready at `/readyz`. There is no mode that keeps serving without the audit log.
- **AUD-1.3.** The audit log is append-only. No operation modifies a record. The only removal is deletion by expiry (AUD-9).
- **AUD-1.4.** The audit log MUST NOT contain: result values, access tokens, whole session tickets, credentials, keys, or the SQL in clear text.
- **AUD-1.5.** Only the audit component writes and reads the store of the audit log. The other components hand it events.
- **AUD-1.6.** The audit log lives outside the processes of Accipiter, in the durable place (OPS-2). Reinstalling or restarting Accipiter does not affect it. On object storage it is also outside the computers of Accipiter; on a local directory (OPS-2.8) it is not, and OPS-2.11 to OPS-2.13 state what protects it then.

## AUD-2 What is recorded

- **AUD-2.1.** Five kinds of event are recorded:

| Kind (`kind`) | When |
|---|---|
| `request` | Every data request: start and end (REC-11) |
| `admin` | Every administration action, with its outcome |
| `audit_read` | Every read of a full receipt, of the technical detail or of the audit log itself |
| `security` | Invalid token, scope above the ceiling, brake on failed attempts: one record when an origin becomes braked (`asked.action = "brake"`, `asked.origin` as in AUD-2.3) and one per token whose scopes were reduced to the ceiling (`asked.action = "scope_above_ceiling"`, with `issuer_id` and `asked.scopes_dropped`); from 0.8.0, one per entry of the cache that does not verify (`asked.action = "cache_entry_corrupt"` and no other member, so that it says nothing of the data, CCH-4.3) |
| `system` | Publication adopted, rejected or withdrawn; model activated or withdrawn; issuers changed (AUD-3.6); start-up and shutdown; worker process lost; repeat that does not match; seal issued |

- **AUD-2.1a.** **Purpose.** Every `request` record carries the field `purpose`, with a value of this closed list: `query` (a query, in any mode, and the session routes, AUD-2.5), `discover` (the functions of `behavior/discover/`), `warm` (warming, JOB-8), `rehearsal` (rehearsal of a model, ADM-4), `repeat` (a repeat, ADM-5) and `export_download` (download of an exported file, JOB-5.4).
- **AUD-2.2.** A request rejected at any stage has a single record, an end record, with its exact code. It is of kind `request`, with the `purpose` of the function the door received (`query` for the query routes), whatever the stage of the rejection; the door gives that purpose to the core with the request, before authentication. A request to an administration route, rejected at any stage, is recorded instead as one `admin` record with `outcome.status = "error"` and its exact code; `security` records are for events that are not the outcome of one request (the brake of IDN-11.7, a scope above the ceiling).
- **AUD-2.3.** **Floods.** Requests rejected by the brake of IDN-11.7 and by the per-minute limits are not recorded one by one: they are grouped in one record per origin and per minute, with the count. An attack therefore cannot fill the audit log. The grouped record is a `request` record with `phase = "end"`, the `purpose` the door gave, `outcome.status = "error"`, the exact code in `outcome.code` and the number of rejections in `outcome.count`; `asked.origin` holds the network origin of IDN-11.7 (an IPv6 /64 prefix or an IPv4 address), both for the brake and for the per-minute limits. Its `request_id` is its own, drawn as for a request: it names the grouped record, not one of the rejected requests, so the record keeps the form of the contract. Minutes are UTC calendar minutes. The record of a minute is written once that minute ends, and at shutdown the minute in progress is written before the final record (AUD-6.4). One record exists per origin, code and minute.
- **AUD-2.5.** **Session routes.** A request to a session route (`openSession`, `describeSession`, `sessionNews`, `renewSession`, `closeSession`, `session/tickets.md`) has one `request` record, an end record, with `purpose = "query"` and in `asked.action` the `operationId`; it has no start record, because no data leaves. Its `session_id` and `pinned` are those of the session the answer describes: the new one for open and renew, the presented one otherwise; a renewal also carries in `asked.target` the `session_id` of the presented ticket. The record is confirmed by the store before the answer is sent; if it cannot be written, the answer is `ACC_AUD_UNAVAILABLE` and no ticket is delivered, while a close already written stays. A rejected request follows AUD-2.2, with the exact cause of SES-2.6 for a ticket. A ticket rejected on any route, `/v1/query` included, is recorded in the end record of that request (AUD-2.2), never in a `security` record.
- **AUD-2.4.** Reading the audit log produces an `audit_read` record with who read and which filter was used, written before the read is delivered.

## AUD-3 Content of a request record

- **AUD-3.1.** **In clear text** (`contracts/audit-record.md`): identifier and kind; instant; `request_id`; door and lane; identity (`issuer_id`, `subject`, user type, actor, `token_id`); effective scopes; names of the roles used; session; what was pinned (model, `manifest_id`, `reference_time`, `time_zone`); names of the metrics and dimensions requested; filters with values according to AUD-4; `plan_hash`, `cache_key.key` and compiler version; executor; outcome (status, error code, rows, bytes, whether it came from the cache, result fingerprint, receipt identifier); times per stage; Menura warnings.
- **AUD-3.1b.** **The names of what was asked.** `asked.metrics` and `asked.dimensions` hold the references of the metrics and fields as `describe` of Menura writes them, never an alias. In the wide-table form they are those the request names. In the SQL form they are the element that each column reads, also inside an expression, when a single one accounts for everything the column reads; a column without one is written with its own name. A rank is in neither list.
- **AUD-3.2.** **Encrypted** (AUD-5): the complete original request, with the values of its filters, without its member `session` (a session ticket is never stored, IDN-1.7; the clear-text part already names the `session_id`), and the security context handed to Menura, with the values of its attributes.
- **AUD-3.3.** The SQL and its parameters are not stored. `plan_hash`, which covers them, is stored. The SQL is regenerated on a repeat (`admin/repeat.md`) and checked against that hash.
- **AUD-3.4.** The instant of each record comes from the injected clock, in UTC with microseconds.
- **AUD-3.5.** **Records in 0.3.0.** Until AUD-4 to AUD-6 enter, a record keeps the form of `contracts/audit-record.md` with this profile: `chain_id` is a UUID version 7 drawn when the replica starts, `seq` counts from 1 in that chain, and `prev_hash` and `hash` follow AUD-6.2, so the chain fields are real from the first version; `sealed` is absent and nothing is encrypted; `asked.filters` is absent, because the filter of a request is an expression that only Menura reads (PRI-5); from 0.5.0 it is written as AUD-4.11 states; `timings_ms` is present only in the end record of a `request` record and holds one key per stage of REC-4 from 1 to 8 that started, the one that failed included, named `receive`, `identify`, `limit`, `pin`, `compile`, `cache`, `execute` and `receipt`, each with the whole milliseconds, truncated, between the start and the end of that stage by the monotonic clock (ENG-4.2).
- **AUD-3.5a.** **Administration records in 0.3.0.** In the same profile, an administration action passes its checks when it passes those of stages 1 and 2 (token, media type, parameters, scope and form of the body), and a decision of the registry, such as a conflict or an invalid model, is the outcome of an applied action; an `admin` record carries in `asked` the action and its target, and in `outcome` the status and the code; `asked.action` is the `operationId` of the route in `doors/api/openapi.yaml` (`adminRegisterModel`, `adminActivateModel`, …) and `asked.target` is the value of its path parameter, absent for a route without one; a purge of the cache adds its range (CCH-7.2); an administration action that passes its checks has a start record (`phase = "start"`, without `outcome`), confirmed by the store before the action is applied, and an end record (`phase = "end"`) with its outcome (ADM-1.2), while a rejected one has only its end record (AUD-2.2).
- **AUD-3.5b.** **Request records.** The start record of a request (REC-11.2) is written after stage 6 and before stage 7, and its end record names who cancelled a cancelled request (REC-12.2) in `outcome.cancelled_by`: `client`, `operator` or `limit`. A request retried under SES-7.5 has one start record and one end record per attempt, all with its `request_id`; the `timings_ms` of the end record of the retry hold only the stages it ran again, from `pin`.
- **AUD-3.5c.** **Storage and forms of a record in 0.3.0.** Each record is one object of the durable place, `audit/<chain_id>/<seq>.json`, where `<seq>` is written as 20 decimal digits with leading zeros; its content is the record in its RFC 8785 canonical form, and it is written only if absent (OPS-2.3), so a record is never overwritten (AUD-1.3). In this profile: `outcome.status` is `ok`, `error` or `cancelled`, and `outcome.code` is present exactly when it is not `ok`; a `system` record carries in `asked.action` the event, from the closed list `startup`, `shutdown`, `source_circuit_opened`, `source_circuit_closed`, `publication_adopted`, `publication_rejected`, `publication_withdrawn`, `cache_publication_withdrawn` (from 0.8.0, CCH-6.4), `model_activated`, `model_withdrawn`, `worker_lost`, `repeat_mismatch`, `seal_issued`, `audit_expired`, `issuers_changed` (AUD-3.6) and `alarm` (OPS-5.7), and in `outcome` the status and, when there is one, the code; the instant is the clock reading truncated toward the past to microseconds (AUD-3.4); `hash` and `prev_hash` are `sha256:` followed by 64 lower-case hexadecimal digits. The first record of a chain is the `startup` record: until the store confirms it, the audit component is not ready and every other event answers `ACC_AUD_UNAVAILABLE`, and it is retried before any other record (AUD-1.2, AUD-6.2).
- **AUD-3.6.** **Changes of the issuers.** At start-up and at each accepted reload (ADM-2.5), a replica compares its issuers with the last ones recorded. The comparison covers, for each issuer: `id`, `issuer`, `user_type`, `lane`, the address of its keys, `max_scopes`, `machine_clients`, from 0.9.0 `agent_clients` (LIM-2.2a; an issuer that declares none compares exactly as before, so the update writes no record), `allow_external_machines`, and the SHA-256 of its `tls_trust_bundle` file (IDN-2.4a). If anything differs, it writes one `system` record with `asked.action = "issuers_changed"` and `asked.changes`, a list sorted by issuer `id`. Each entry holds `issuer_id`, `change` (`added`, `removed` or `changed`), `fields` with the names of the changed fields only when `change` is `changed`, and `scopes_added` and `scopes_removed` when `max_scopes` changed. No value of a secret or of a trust bundle is written, only the hash. The last recorded issuers are kept in the durable place at `identity/issuers.json`, which holds the record's `chain_id` and `seq` and a hash of the compared fields. The file is replaced "only if unchanged" (OPS-2.3), so replicas that start with the same issuers write one record between them. A replica first claims the change: it writes the file with the new hash and `claimed_at` (its clock), without `chain_id` and `seq`; it then writes the record and completes the file with them. A file without `chain_id` and `seq` is a claim. A start that finds a claim for its own hash waits for it while `claimed_at` is less than 60 seconds **[Default]** old by its clock, and after that takes it over (replacing the file only if unchanged) and writes the record itself, so a change is never left without a record. The first start of an installation records every issuer as `added`. A record that cannot be written stops the start or rejects the reload, as AUD-1.2 states. Changes made outside Accipiter, by a tool such as `ornis`, are recorded this way too.

## Fields, configuration and codes

| Code | Rule | Class |
|---|---|---|
| `ACC_AUD_UNAVAILABLE` | AUD-1.2 | `unavailable` |

## Test cases

| # | Case | Expected result | Rule |
|---|---|---|---|
| 1 | The store of the audit log is down | No data leaves; `/readyz` not ready | AUD-1.2 |
| 2 | A search for tokens, figures and SQL in the audit log after a thousand requests | None appears | AUD-1.4 |
| 3 | A request rejected for an invalid token | One record with the exact code | AUD-2.2 |
| 4 | Ten thousand requests braked from one origin in one minute | One record with the count | AUD-2.3 |
| 4b | Start-up after `accipiter:operate` is added to the `max_scopes` of issuer `corp` | One `system` record `issuers_changed`, with `corp`, `changed`, `max_scopes` and `scopes_added = ["accipiter:operate"]` | AUD-3.6 |
| 4c | Two replicas start at once with the same changed issuers | Exactly one `issuers_changed` record | AUD-3.6 |
| 4d | A restart with no change | No `issuers_changed` record | AUD-3.6 |
| 4e | A claim without `chain_id` and `seq`, `claimed_at` 61 seconds old, then a start with the same issuers | That start writes the `issuers_changed` record and completes the file | AUD-3.6 |
| 4a | A session opened; a query with an altered ticket | One end record with `purpose = "query"` and `asked.action = "openSession"`; one end record with `ACC_SES_TICKET_SIGNATURE` and no `security` record | AUD-2.5 |
| 5 | An auditor reads the audit log | An `audit_read` record remains | AUD-2.4 |
