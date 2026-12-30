# Observability

## Purpose

What Accipiter emits for monitoring, and what it must never emit.

## Depends on

[`../behavior/errors.md`](../behavior/errors.md) (ERR-1.6), [`../behavior/audit/reading-and-expiry.md`](../behavior/audit/reading-and-expiry.md) (AUD-8.6), [`../behavior/audit/records.md`](../behavior/audit/records.md) (AUD-1.2).

## OPS-5 Observability

- **OPS-5.1.** Accipiter emits traces, metrics and technical logs with OpenTelemetry (OTLP), over HTTP with protobuf bodies to `<telemetry.otlp_endpoint>/v1/traces`, `/v1/metrics` and `/v1/logs` (an HTTPS address; HTTP only in development mode). Every item carries the `request_id`. Without `telemetry.otlp_endpoint`, nothing is exported.
- **OPS-5.2.** Observability MUST NOT contain: data values, filter values, SQL, access tokens, session tickets, receipts, credentials or physical table names. User identifiers appear only in the audit log, never in metrics.
- **OPS-5.3.** The internal detail of an error (ERR-1.6) goes to a restricted technical log, separate from the general stream. In 0.3.0 the restricted technical log is written to standard error as JSON lines (`{"time", "request_id", "code", "detail"}`), where the platform's log collector reads it with restricted access; the general stream goes out through OTLP (OPS-5.1). The lines of IDN-11.9 keep their own form. From 0.6.0 each line also carries the members of ADM-10.4.
- **OPS-5.4.** Minimum metrics: requests by door, lane and outcome; duration by stage; cache hits; rows and bytes delivered; lane and queue occupancy; worker processes alive and replaced; circuit breaker state; sealing delay; age of the adopted publication; issuer failures. The names, types and labels are those of the table below; no label carries a user, a value, a filter, SQL or a physical table name (OPS-5.2). Metrics of functions that a version does not offer yet are not emitted. The histograms in seconds have the boundaries 0.005, 0.01, 0.025, 0.05, 0.1, 0.25, 0.5, 1, 2.5, 5, 10, 30, 60, 120 and 300 from 0.9.0: those that the libraries give by default put every wait below 5 seconds together. An answer that streams is counted when it ends, not when its headers leave, and its `outcome` is that of its end (from 0.10.0). From 0.9.0 the label `lane` of `accipiter_requests_total` is the lane of the request (LIM-2.2), and `none` when it ended before its identity was known.
- **OPS-5.5.** If the observability destination does not respond, Accipiter keeps serving. Observability never blocks a request. (The audit log does: AUD-1.2.)
- **OPS-5.6.** Forwarding to the company's security system (AUD-8.6) uses OpenTelemetry logs, in the format of AUD-8.7, to an endpoint of its own. It enters with AUD-8.6, in 0.5.0.
- **OPS-5.7.** **Alarms before the alarm list (ADM-6).** Until ADM-6 exists, an alarm is recorded as an audit record of category `system` (AUD-3.5) whose `asked.action` is `alarm`, whose `asked.target` is the alarm type and whose `outcome` is `{"status": "ok", "alarm": "open"}` when it opens and `{"status": "ok", "alarm": "closed"}` when it closes, with no detail and no business data; and as the metric `accipiter_alarms_total` with the label `type`, counted once when the alarm opens. An alarm without a closing condition has no closing record.

| Metric | Type | Labels |
|---|---|---|
| `accipiter_requests_total` | counter | `door`, `lane`, `outcome` (`ok` or the error class) |
| `accipiter_stage_duration_seconds` | histogram | `stage` (1 to 10) |
| `accipiter_cache_hits_total` | counter | `tier` (`memory` or `shared`) |
| `accipiter_cache_misses_total` | counter | `tier` |
| `accipiter_cache_entries` | gauge | `tier` |
| `accipiter_cache_bytes` | gauge | `tier` |
| `accipiter_cache_evictions_total` | counter | `tier`, `reason` (`space`, `version`, `withdrawn` or `purge`) |
| `accipiter_cache_discarded_total` | counter | `tier`, `reason` (`corrupt`, `too_large`, `no_room` or `pending`) |
| `accipiter_cache_shared_failures_total` | counter | none |
| `accipiter_rows_delivered_total` | counter | `door` |
| `accipiter_bytes_delivered_total` | counter | `door` |
| `accipiter_lane_occupancy` | gauge | `lane` |
| `accipiter_queue_length` | gauge | `lane` |
| `accipiter_queue_wait_seconds` | histogram | `lane` |
| `accipiter_workers_alive` | gauge | `lane` |
| `accipiter_workers_replaced_total` | counter | `lane`, `reason` (`lost`, `unresponsive`, `unhealthy`, `recycled` or `publication`) |
| `accipiter_circuit_breaker_open` | gauge | `source` (the logical data source name) |
| `accipiter_sealing_delay_seconds` | gauge | none |
| `accipiter_publication_age_seconds` | gauge | none |
| `accipiter_issuer_failures_total` | counter | `issuer` (the issuer `id`), `kind` (`keys` or `introspection`) |
| `accipiter_alarms_total` | counter | `type` |

## Test cases

| # | Case | Expected result | Rule |
|---|---|---|---|
| 1 | Search for secrets, SQL and values in traces, metrics and logs | None appear | OPS-5.2 |
| 2 | Observability destination down | Accipiter keeps serving | OPS-5.5 |

## Open verification

- OPS-5.6: the formats that the company's security systems accept.
