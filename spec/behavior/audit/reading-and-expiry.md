# Audit log: reading, verification and expiry

## Purpose

Who may read the audit log and what they receive, how its integrity is verified, and how records
expire without breaking the chain.

## Depends on

[`records.md`](records.md), [`chain-and-seals.md`](chain-and-seals.md) (AUD-6, AUD-7), [`../admin/repeat.md`](../admin/repeat.md).

## AUD-8 Reading and verification

- **AUD-8.1.** **Search** requires `accipiter:audit`. It allows filtering by time range (mandatory), user, kind, door, metric, status and error code. It returns only the clear-text part, in pages.
- **AUD-8.2.** **My queries** requires `accipiter:query`. It returns only the `request` records of the identity that asks, with a subset of fields: instant, session, metrics and dimensions, status, error code, rows, whether it came from the cache, and receipt identifier.
- **AUD-8.3.** **Verify** requires `accipiter:audit`. For a time range it checks: the hash of each record; the chaining; the continuity of the sequence numbers; the signature of each seal; the chaining of the seals; and that each seal matches the chain. It returns "intact" or the first discrepancy, with its chain and its sequence number.
- **AUD-8.4.** Verification also exists as a local command (`accipiter audit verify`), which can run with only the public seal keys, without a running Accipiter.
- **AUD-8.5.** **Usage statistics** requires `accipiter:operate` or `accipiter:admin`. It delivers counts per metric, dimension, door and day. It contains no identities.
- **AUD-8.6.** **Forwarding to the security system.** If `[audit.forward]` is configured, each record is forwarded in its clear-text part, after it is confirmed in the audit log, as an OpenTelemetry log record (OPS-5.6). A forwarding failure does not stop Accipiter or delay any request: it is retried and an alarm is recorded.
- **AUD-8.7.** **Format of a forwarded record.** Each record is one OTLP log record, sent over HTTP with a protobuf body to `<audit.forward.otlp_endpoint>/v1/logs` (an HTTPS address; HTTP only in development mode). This endpoint is distinct from `telemetry.otlp_endpoint`, and the two streams are never mixed.
  - `event_name` is `accipiter.audit.record`; `severity_number` is `INFO`; `time_unix_nano` is the instant of the record.
  - `body` is the clear-text part, as a string holding the JSON that Search returns for it (AUD-8.1).
  - Attributes: `accipiter.audit.chain_id`, `accipiter.audit.seq`, `accipiter.audit.category` and `accipiter.audit.hash`.
  - Resource attributes: `service.name` = `accipiter`, `service.version` and `service.instance.id` (the replica).
  - The sealed part, data values, tokens and tickets are never sent (OPS-5.2).
  - If `[audit.forward].authorization` names a secret, its value is sent as the `Authorization` header; it is never logged.
- **AUD-8.8.** **Order and delivery.** Records of one chain are sent in the order of their sequence numbers, at least once. A receiver removes duplicates by (`chain_id`, `seq`). Each replica keeps the last sequence number the receiver accepted, in the durable place at `audit-forward/<chain_id>.json`, written after each accepted batch. After a restart, it sends again from the record after that one. A batch holds at most 512 records **[Default]**.
- **AUD-8.9.** **Failure.** A rejected or unanswered batch is retried with a delay that doubles from 1 second up to 60 seconds **[Default]**. After 5 minutes **[Default]** without an accepted batch, the alarm `audit_forward_failed` is raised, and it closes when a batch is accepted again. Records not yet forwarded stay in the audit log. They are sent once the receiver answers, unless their period has expired first (AUD-9.2); a gap of that kind is reported in the alarm's detail, with its chain and sequence numbers.

## AUD-9 Expiry

- **AUD-9.1.** The retention period is mandatory in the configuration. It has no default value.
- **AUD-9.2.** Deletion is by whole periods. When a period expires, its records are removed and **its period key is destroyed**.
- **AUD-9.3.** Of each chain, for each deleted period, a summary is kept: `chain_id`, first and last sequence number, and the hash of the last record. With it, verification checks that what is kept continues what was deleted.
- **AUD-9.4.** Seals are not deleted.
- **AUD-9.5.** The deletion is recorded as a `system` event, with the periods removed.
- **AUD-9.6.** The models that were active are kept for at least the same period, because without them a query cannot be repeated (`admin/repeat.md`). Manifests and catalog documents need not be copied: Mergus never deletes them (MG-REQ-0257).

## Fields, configuration and codes

| Code | Rule | Class |
|---|---|---|
| `ACC_AUD_RANGE_REQUIRED` | AUD-8.1 | `invalid_request` |
| `ACC_AUD_RANGE_EXPIRED` | AUD-9.2 | `gone` |
| `ACC_AUD_INTEGRITY_BROKEN` | AUD-8.3 | Result of verifying, and alarm |

## Test cases

| # | Case | Expected result | Rule |
|---|---|---|---|
| 1 | One character of a record is altered in the store | Verification points at that record | AUD-8.3 |
| 2 | An intermediate record is deleted | Verification points at the gap in the sequence | AUD-8.3 |
| 3 | The last records of a chain are deleted | Verification detects it through the last seal | AUD-8.3 |
| 4 | Verification without a running Accipiter | Works with the public keys | AUD-8.4 |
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
