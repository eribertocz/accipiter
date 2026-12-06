# 0080 — Messages of two DuckDB executor codes

**Decided by:** Specification author (technical decision, FLU-11.1). **Date:** 2026-12-06. **Status:** accepted.

## Context

`ACC_EXD_VERSION_EXPIRED` (EXD-4.7) and `ACC_EXD_SOURCE_ENGINE_MISMATCH` (EXD-4.10) are client
codes of the registry, but ERR-1.10 gave them no fixed message (#150).

## Decision

Option A of #150. ERR-1.10 gains:

| Code | Message |
|---|---|
| `ACC_EXD_SOURCE_ENGINE_MISMATCH` | A data source is not of the declared type. Try again later. |
| `ACC_EXD_VERSION_EXPIRED` | The data version of this publication is no longer available. |

## Consequences

None beyond the two messages.
