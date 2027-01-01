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
- **ADM-7.2.** **Warm plan.** From 0.11.0. It is read and replaced whole (JOB-8.1a). Each entry is validated by compiling it, with its profile, over the active model and the adopted publication; one invalid entry rejects the whole plan with `ACC_ADM_WARM_PLAN_INVALID`, whose `location` is that of the entry, with the Menura diagnostics if there are any. Without an active model or an adopted publication a plan with entries is rejected with the code a query would receive. The current plan and its earlier versions are kept.
- **ADM-7.3.** **Rotating a key.** For each use (receipts, tickets, seals, cache, audit log) there is a rotation action: the new key is added to the secrets store and Accipiter is told to use it. The rules of each key are in its file (RCP-4.5, SES-2.9, CCH-4.4, AUD-5.2).
- **ADM-7.4.** **Revoking a receipt key:** RCP-4.6.

## ADM-8 Maintenance and upgrade

- **ADM-8.1.** **Drain.** A draining replica stops accepting new requests (it answers `ACC_ADM_DRAINING` with `retry_after_seconds`), declares itself not ready at `/readyz`, finishes the requests in progress up to a maximum time and returns to the queue the jobs it did not finish.
- **ADM-8.2.** **Orderly shutdown.** On receiving the signal to terminate, a replica drains, closes its chain of the audit log (AUD-6.4), issues a seal and ends.
- **ADM-8.3.** **Upgrading.** The data of the user passes to the new version by itself, with no command and no step that converts it (RDM-9.3). A replica of version N+1 reads all that N left in the durable place and in the seals place: the audit log with its seals and period keys, the receipts kept for `GET /v1/receipts/{id}` (API-4.2), the receipt key history `receipt-keys/` (RCP-4.3), the model registry with the active model (ADM-3), the adopted publications, the last recorded issuers (AUD-3.6) and the marks. **Before 1.0.0**, every replica of N stops before the first one of N+1 starts, and nothing promises that N reads what N+1 writes: whoever wants to go back restores the copy taken before the upgrade (ADM-9). A session ticket, a cache entry and the status of a request MAY stop being valid with the upgrade: the client opens another session, and the result is calculated again. No form is written because an earlier version reads it, and none is read because an earlier version wrote it (RDM-9.1). **From 1.0.0**, two consecutive versions of one major version MUST be able to coexist, so that the upgrade goes replica by replica without stopping (an upgrade to a new major version stops every replica, as before 1.0.0): each reads what the other writes, and a function that N+1 adds is not served by a replica of N. How the test is run is TST-2.14.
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
| 4 | From 1.0.0, an upgrade from N to N+1, replica by replica, under load | No request fails because of the upgrade | ADM-8.3 |
| 4a | Data written by the downloaded release binary of N (audit log, kept receipts, `receipt-keys/`, model registry); every replica of N stops, and one of N+1 starts over the same places | N+1 reads all of it: the audit log verifies, the receipts are served to their owner, the keys are published and the active model is served | ADM-8.3 |
| 5 | Restoring the backup | The audit log verifies intact | ADM-9.3 |
| 6 | A request that waits in a queue: its status in the durable place | `queued` with its `queue_position`, as the API answers it | ADM-8.3, API-6.1 |
