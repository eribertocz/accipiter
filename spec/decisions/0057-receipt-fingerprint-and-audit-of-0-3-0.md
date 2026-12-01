# 0057 — Fingerprint, receipt and audit records of 0.3.0

**Decided by:** Specification author (technical decision, FLU-11.1). **Date:** 2026-12-01. **Status:** accepted.

## Context

The review of the 0.3.0 scope found four gaps around the first signed receipt: the expansion of
LtHash32 (BLAKE2xb) is not in `aws-lc-rs` and TEC-2.2 forbids implementing it; the receipt schema
requires fields whose rules enter after 0.3.0; the JWKS members of RCP-4.3 were unnamed; and the
audit record requires chain fields whose rules (AUD-6) enter in 0.5.0.

## Decisions

| Gap | Decision | Rules |
|---|---|---|
| Element hash of LtHash32 | HKDF-SHA-512 from `aws-lc-rs`, expanded to 4096 bytes; `acc-fp1` publishes its own vectors, checked by an independent implementation in CI | RCP-3.3b, TEC-4.2 |
| Byte encodings | Schema hash, row count (8 bytes), sum (4096 bytes, lanes little-endian), hexadecimal after `acc-fp1:`, one NaN, `-0.0` as `+0.0` | RCP-3.3b |
| Receipt over live tables | `not_reproducible`, `live_tables`, null `data_as_of` and `repeatable_until`, hash of the sorted list of tables with null versions | RCP-2.10 |
| `computed_at` | When the executor delivered the last batch | RCP-2.2 |
| JWKS of receipts | RFC 8037 keys, `kid` by RFC 7638, `accipiter_signs_from`, `accipiter_signs_until`, `accipiter_revoked_from` | RCP-4.3 |
| Audit records before AUD-4 to AUD-6 | Real chain fields from 0.3.0 (AUD-6.2 hashing), no `sealed`, filters by name only, admin `asked` and `outcome` | AUD-3.5 |
| Start record and cancellation | Start record between stages 6 and 7; `outcome.cancelled_by` is `client`, `operator` or `limit` | AUD-3.5, REC-11.2, REC-12.2 |

## Rejected

- Implementing BLAKE2xb to match Folly's vectors: forbidden by TEC-2.2.
- Leaving the chain fields as placeholders until 0.5.0: real hashes cost little and keep 0.3.0
  records verifiable once AUD-8 arrives.
