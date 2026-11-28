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
- **AUD-8.6.** **Forwarding to the security system.** If configured, each record is forwarded in its clear-text part, after it is confirmed in the audit log. A forwarding failure does not stop Accipiter: it is retried and an alarm is recorded. **[To verify]**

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

## Open verification

- AUD-8.6: the standard format for forwarding records to a security system.
