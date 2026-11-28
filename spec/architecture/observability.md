# Observability

## Purpose

What Accipiter emits for monitoring, and what it must never emit.

## Depends on

[`../behavior/errors.md`](../behavior/errors.md) (ERR-1.6), [`../behavior/audit/reading-and-expiry.md`](../behavior/audit/reading-and-expiry.md) (AUD-8.6), [`../behavior/audit/records.md`](../behavior/audit/records.md) (AUD-1.2).

## OPS-5 Observability

- **OPS-5.1.** Accipiter emits traces, metrics and technical logs with OpenTelemetry (OTLP). Every item carries the `request_id`.
- **OPS-5.2.** Observability MUST NOT contain: data values, filter values, SQL, access tokens, session tickets, receipts, credentials or physical table names. User identifiers appear only in the audit log, never in metrics.
- **OPS-5.3.** The internal detail of an error (ERR-1.6) goes to a restricted technical log, separate from the general stream.
- **OPS-5.4.** Minimum metrics: requests by door, lane and outcome; duration by stage; cache hits; rows and bytes delivered; lane and queue occupancy; worker processes alive and replaced; circuit breaker state; sealing delay; age of the adopted publication; issuer failures.
- **OPS-5.5.** If the observability destination does not respond, Accipiter keeps serving. Observability never blocks a request. (The audit log does: AUD-1.2.)
- **OPS-5.6.** Forwarding to the company's security system (AUD-8.6) uses OpenTelemetry logs. **[To verify]**

## Test cases

| # | Case | Expected result | Rule |
|---|---|---|---|
| 1 | Search for secrets, SQL and values in traces, metrics and logs | None appear | OPS-5.2 |
| 2 | Observability destination down | Accipiter keeps serving | OPS-5.5 |

## Open verification

- OPS-5.6: the formats that the company's security systems accept.
