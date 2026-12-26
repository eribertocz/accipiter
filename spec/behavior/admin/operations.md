# Administration: operations

## Purpose

What an operator sees and does on a running Accipiter: status, requests and alarms; cache, warm
plan and keys; maintenance, upgrade and backup. It also lists the administration paths, the
commands and the alarm types.

## Depends on

[`configuration.md`](configuration.md) (ADM-1), [`models.md`](models.md), [`repeat.md`](repeat.md), [`../limits/lanes-and-fairness.md`](../limits/lanes-and-fairness.md) (LIM-11.4), [`../cache.md`](../cache.md) (CCH-1.3a, CCH-7, CCH-9), [`../audit/chain-and-seals.md`](../audit/chain-and-seals.md) (AUD-6.4), [`../../architecture/observability.md`](../../architecture/observability.md).

## ADM-6 Status, requests and alarms

- **ADM-6.1.** **Status** (`accipiter:operate`). From 0.9.0 with the members of LIM-11.4a, and the rest from 0.12.0. It shows: version; active model; adopted publication and those rejected with their reason; lanes, processes and queues (LIM-11.4); circuit breakers; state of the audit log and last seal, with the protection of OPS-2.13 and that of each seal file (OPS-2.11); usage of the cache and of the work storage; issuers and the state of their keys.
- **ADM-6.2.** **Requests** (`accipiter:operate`). It lists what is queued or executing, with user, lane, time and status, and allows cancelling. It does not show the question: only the metrics and dimensions, like the clear-text part of the audit log.
- **ADM-6.3.** **Alarms** (`accipiter:operate`). A closed list of types (below). Each alarm has a type, an instant, a detail without business data and a status (`open`, `acknowledged`). Acknowledging an alarm is recorded.
- **ADM-6.4.** Alarms are also published as metrics and observability events (`architecture/observability.md`), so that the monitoring system of the company notifies people. Accipiter sends no emails or messages.

## ADM-7 Cache, warm plan and keys

- **ADM-7.1.** Seeing the usage of the cache and purging: CCH-7 and CCH-9.
- **ADM-7.2.** **Warm plan.** It is read and replaced whole. Each entry is validated by compiling it; one invalid entry rejects the whole plan. The current plan and its earlier versions are kept.
- **ADM-7.3.** **Rotating a key.** For each use (receipts, tickets, seals, cache, audit log) there is a rotation action: the new key is added to the secrets store and Accipiter is told to use it. The rules of each key are in its file (RCP-4.5, SES-2.9, CCH-4.4, AUD-5.2).
- **ADM-7.4.** **Revoking a receipt key:** RCP-4.6.

## ADM-8 Maintenance and upgrade

- **ADM-8.1.** **Drain.** A draining replica stops accepting new requests (it answers `ACC_ADM_DRAINING` with `retry_after_seconds`), declares itself not ready at `/readyz`, finishes the requests in progress up to a maximum time and returns to the queue the jobs it did not finish.
- **ADM-8.2.** **Orderly shutdown.** On receiving the signal to terminate, a replica drains, closes its chain of the audit log (AUD-6.4), issues a seal and ends.
- **ADM-8.3.** **Upgrading without stopping.** Two consecutive versions of Accipiter MUST be able to coexist: a replica of version N+1 reads the tickets, the cache entries, the queue of jobs and the audit log written by N, and what N+1 writes is readable by N while the upgrade lasts. What stays in the durable place after it is also readable by N, `accipiter backup verify` included, so that going back stays possible: from 0.9.0, the stored status of a request that waits in a queue is `running` with its `queue_position`, which 0.8.0 reads as `running`, and the API answers `queued` (API-6.1). A change that prevents it requires a major version. What a replica reads is what the earlier version writes: from 0.3.0 to 0.4.0, the audit log (chains, seals and period keys), the receipts kept for `GET /v1/receipts/{id}` (API-4.2), the receipt key history `receipt-keys/` (RCP-4.3) and the model registry (ADM-3); 0.3.0 writes no tickets, cache entries, jobs nor adoption list. A function that N+1 adds is not served by a replica of N: during the upgrade from 0.3.0 to 0.4.0, a 0.3.0 replica answers `ACC_NOT_YET_AVAILABLE` to the session routes (RDM-4.1) and to a query with a ticket in its `session` field (REC-2.3); this is accepted for the first version of a function and is not a failure because of the upgrade. How the test is run is TST-2.14.
- **ADM-8.4.** During an upgrade, a replica with another engine version uses another partition of the cache (CCH-1.3a). A replica with another Menura version and the same engine does share: if its SQL differs, its keys already differ.

## ADM-9 Backup

- **ADM-9.1.** Backed up: configuration files; durable store (audit log, receipts, registered models, active model and history, warm plan); seals place; and the secrets store.
- **ADM-9.2.** Not backed up: cache, jobs, exports, temporary spools or counters.
- **ADM-9.3.** After a backup is restored, `accipiter audit verify` MUST find the audit log intact up to the last seal backed up.

## Fields, configuration and codes

Scopes are written without the prefix `accipiter:`.

| Method and path | Function | Scope |
|---|---|---|
| `GET /v1/admin/status` | Status | `operate` |
| `GET /v1/admin/requests` · `DELETE /v1/admin/requests/{id}` | Requests and cancel | `operate` |
| `GET /v1/admin/alarms` · `POST /v1/admin/alarms/{id}/acknowledge` | Alarms | `operate` |
| `POST /v1/admin/config/reload` | Reload | `admin` |
| `GET /v1/admin/models` · `POST /v1/admin/models` | See and register | `admin` |
| `POST /v1/admin/models/{version}/rehearse` | Rehearse | `admin` |
| `POST /v1/admin/models/{version}/propose` · `/approve` · `/activate` | Activate | `admin` |
| `POST /v1/admin/models/rollback` | Roll back | `admin` |
| `POST /v1/admin/models/{version}/withdraw` | Withdraw | `admin` |
| `GET /v1/admin/publications` | State of the data | `operate` |
| `GET /v1/admin/cache` · `POST /v1/admin/cache/purge` | Cache | `admin` |
| `GET /v1/admin/warm-plan` · `PUT /v1/admin/warm-plan` | Warm plan | `admin` |
| `POST /v1/admin/keys/{use}/rotate` · `/revoke` | Keys | `admin` |
| `POST /v1/admin/drain` | Drain | `admin` |
| `POST /v1/admin/repeat` | Repeat | `audit` |

| Command | What it does | Needs a running Accipiter |
|---|---|---|
| `accipiter serve` | Starts the service | — |
| `accipiter check [--connect]` | Checks the installation | No |
| `accipiter identity explain` | Permission simulator (IDN-13) | No |
| `accipiter audit verify` | Verifies the audit log (AUD-8.4) | No |
| `accipiter receipt verify` | Verifies a receipt (RCP-6.3) | No |
| `accipiter admin …` | The functions of the previous table, through the API | Yes |

Alarm types (closed list, ADM-6.3):

| Alarm type | Raised by |
|---|---|
| `publication_rejected` | SES-6.4 |
| `publication_withdrawn` | SES-6.8 |
| `model_incompatible` | SES-6.4 |
| `repeat_mismatch` | ADM-5.5 |
| `plan_mismatch` | ADM-5.3 |
| `regeneration_mismatch` | RCP-5.2 |
| `audit_integrity_broken` | AUD-8.3 |
| `audit_seal_delayed` | AUD-7.4 |
| `audit_forward_failed` | AUD-8.6 |
| `audit_expiry_failed` | AUD-9.9 |
| `source_circuit_open` | LIM-9.6 |
| `source_not_read_only` | EXC-1.3 |
| `engine_untested_version` | EXC-2.3 |
| `cancel_not_confirmed` | EXC-4.4 |
| `worker_lost` | EXD-1.5 |
| `result_schema_mismatch` | REC-8.5 |
| `cache_entry_corrupt` | CCH-4.3 |
| `issuer_keys_unavailable` | IDN-4.2 |
| `scope_above_ceiling` | IDN-6.3 |
| `config_reload_rejected` | ADM-2.5 |
| `value_search_field_too_large` | DIS-9.3 |
| `storage_near_full` | OPS-2.6 |
| `value_search_field_excluded` | DIS-9.2a |
| `seal_copy_failed` | OPS-2.12 |
| `seal_timestamp_failed` | AUD-7.8 |
| `clock_skew` | OPS-1.4 |

| Code | Rule | Class |
|---|---|---|
| `ACC_ADM_WARM_PLAN_INVALID` | ADM-7.2 | `invalid_request` |
| `ACC_ADM_DRAINING` | ADM-8.1 | `unavailable` |

## Test cases

| # | Case | Expected result | Rule |
|---|---|---|---|
| 1 | The list of requests for the operator | No filter values | ADM-6.2 |
| 2 | A warm plan with one invalid entry | Rejected whole | ADM-7.2 |
| 3 | Draining a replica with requests in progress | They finish; new ones receive `ACC_ADM_DRAINING` | ADM-8.1 |
| 4 | An upgrade from N to N+1, replica by replica, under load | No request fails because of the upgrade | ADM-8.3 |
| 4a | Data written by the downloaded 0.3.0 release binary (audit log, kept receipts, `receipt-keys/`, model registry), then a 0.4.0 replica alongside it | 0.4.0 reads all of it (the audit log verifies, the receipts are served, the keys are published, the active model is served); 0.3.0 keeps reading what 0.4.0 writes; a 0.3.0 replica answers `ACC_NOT_YET_AVAILABLE` to a session ticket in `session` | ADM-8.3 |
| 5 | Restoring the backup | The audit log verifies intact | ADM-9.3 |
| 6 | A request that waits in a queue of 0.9.0: its status read and cancelled through a replica of 0.8.0, and `backup verify` of 0.8.0 over the durable place afterwards | `running`, and cancelled; the copy verifies | ADM-8.3 |
