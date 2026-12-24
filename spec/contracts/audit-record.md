# Contract: `accipiter.audit_record`

## Purpose

One record of the audit log: its clear-text part and the envelope of its encrypted part.

## Depends on

[`README.md`](README.md) (CON-1), [`../behavior/audit/records.md`](../behavior/audit/records.md) (AUD-2, AUD-3), [`../behavior/audit/personal-data.md`](../behavior/audit/personal-data.md) (AUD-4), [`../behavior/audit/chain-and-seals.md`](../behavior/audit/chain-and-seals.md) (AUD-5, AUD-6).

## Fields, configuration and codes

| Field | Content |
|---|---|
| `contract`, `contract_version` | `accipiter.audit_record` |
| `chain_id`, `seq`, `prev_hash`, `hash` | Chain (AUD-6) |
| `kind`, `phase`, `purpose` | Kind; `start` or `end` in `request` and `admin` records (ADM-1.2); purpose (AUD-2.1a) |
| `time` | RFC 3339, UTC, microseconds |
| `request_id`, `door`, `lane` | — |
| `identity` | `issuer_id`, `subject`, `user_type`, `actor`, `token_id` |
| `scopes`, `roles`, `attribute_names` | — |
| `session_id`, `pinned` | `model`, `manifest_id`, `reference_time`, `time_zone` |
| `asked` | `metrics`, `dimensions`, `filters` (entries `{fields, operator, values, inlined}`, AUD-4.11), `form` (`query` or `sql`); in other kinds, `action` and the members its rule names (for example `changes`, AUD-3.6); `origin` in a grouped rejection (AUD-2.3) and a `security` record; `scopes_dropped` in a `scope_above_ceiling` record (AUD-2.1); `range`, `table` and `manifest_id` in the records of the cache (CCH-6.4, CCH-7.2) |
| `plan` | `plan_hash`, `cache_key`, `producer`, `dialect`, `data_source` |
| `outcome` | `status`, `code`, `rows`, `bytes`, `cache`, `result_fingerprint`, `receipt_id`, `shared_execution`; `count` in a grouped rejection (AUD-2.3); `mark` and `entries_removed` in the records of the cache (CCH-6.4, CCH-7.2) |
| `timings_ms` | Per stage |
| `warnings` | Codes of the Menura warnings |
| `sealed` | Encrypted sealed part: `period`, `nonce`, `ciphertext` |
