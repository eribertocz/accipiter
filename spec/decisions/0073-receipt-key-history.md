# 0073 — Where the history of receipt keys is kept

**Decided by:** Specification author (technical decision, FLU-11.1). **Date:** 2026-12-05. **Status:** accepted.

## Context

RCP-4.3 keeps the first instant each receipt key signed in the durable store, but named no object.
Found while preparing the receipt issue of 0.3.0.

## Decision

| Rule | Change |
|---|---|
| RCP-4.3 | One object per key, `receipt-keys/<kid>.json` (`kid`, `x`, `accipiter_signs_from`), written only if absent the first time the key signs, before that receipt leaves; `accipiter_signs_until` is derived from the next newer key |

## Consequences

The durable place stays append-only: rotation adds an object and rewrites none.
