# Administration: repeat

## Purpose

How an auditor checks that a past result can be obtained again, exactly, from its audit record
and its receipt, without the auditor seeing the rows.

## Depends on

[`configuration.md`](configuration.md) (ADM-1), [`../audit/chain-and-seals.md`](../audit/chain-and-seals.md) (AUD-5.3), [`../audit/records.md`](../audit/records.md) (AUD-2.1a), [`../receipt/result-fingerprint.md`](../receipt/result-fingerprint.md).

## ADM-5 Repeating from the receipt

- **ADM-5.1.** Repeating requires `accipiter:audit`. It receives the `request_id` of a past request that ended successfully.
- **ADM-5.2.** Accipiter decrypts the sealed part of the audit record (AUD-5.3) and rebuilds: the original request, the original security context and what was pinned (model, publication, `reference_time`, `time_zone`).
- **ADM-5.3.** **First check: the plan.** The request is compiled again with the model and the catalog state of then. The `plan_hash` obtained MUST equal the recorded one. If it differs and the compiler version is the same, the verdict is `plan_mismatch` and an alarm is recorded. If the compiler version changed, plan hashes are not compared: the verdict carries the mark `compiler_changed`, without an alarm, and the repeat continues. **[Verified: Menura specification author, the same SQL and `plan_hash` are not guaranteed across compiler versions, 2026-11-28]**
- **ADM-5.4.** **Second check: the result.** The query is executed in the lane `background`, reading exactly the original data versions and **without using the cache**. The fingerprint obtained is compared with the recorded one.
- **ADM-5.5.** Verdicts: `match`; `mismatch` (alarm and `system` event); `plan_mismatch`; `not_repeatable` (live tables, versions outside the retention window, or an expired period of the audit log); `engine_changed` (the engine is no longer the version it was computed with: it is executed, and a difference is not an alarm).
- **ADM-5.5a.** **Known limit.** Repeating exactly requires the same compiler and the same engine the result was computed with. After Menura or the engine is updated, a repeat is still useful (it compares the result), but a difference no longer proves an alteration: the verdict says so (`compiler_changed`, `engine_changed`) and produces no alarm.
- **ADM-5.6.** The response contains the verdict, the two fingerprints and the two numbers of rows. **It does not contain the rows** **[Default: the repeat uses the permissions of the original user, which may be wider than those of the auditor]**.
- **ADM-5.7.** The repeat is recorded with the purpose `repeat` (AUD-2.1a), linked to the original request, with who requested it.
- **ADM-5.8.** A repeat produces no user-level receipt and does not alter the original receipt.

## Fields, configuration and codes

| Code | Rule | Class |
|---|---|---|
| `ACC_ADM_REPEAT_NOT_FOUND` | ADM-5.1 | `not_found` |

## Test cases

| # | Case | Expected result | Rule |
|---|---|---|---|
| 1 | Repeating a request of yesterday | `match` | ADM-5.5 |
| 2 | Repeating after a datum of that version was altered by hand | `mismatch`, with alarm | ADM-5.5 |
| 3 | Repeating a request over a live table | `not_repeatable` | ADM-5.5 |
| 4 | Repeating outside the retention window | `not_repeatable` | ADM-5.5 |
| 5 | The response of a repeat | No rows | ADM-5.6 |
| 6 | Repeating with the result in the cache | Executed all the same | ADM-5.4 |
| 7 | Repeating without `accipiter:audit` | 403 | ADM-5.1 |
