# Contract: `accipiter.audit_seal`

## Purpose

The signed statement of the state of the audit chains at one instant.

## Depends on

[`README.md`](README.md) (CON-1), [`../behavior/audit/chain-and-seals.md`](../behavior/audit/chain-and-seals.md) (AUD-7).

## Fields, configuration and codes

| Field | Content |
|---|---|
| `seal_seq`, `prev_seal_hash` | Chaining of the seals |
| `time` | Instant of the seal |
| `chains` | List of `chain_id`, `seq`, `hash` |
| `kid`, `signature` | Key and Ed25519 signature |
| `tsa_token` | Optional (AUD-7.5) |
