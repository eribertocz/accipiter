# 0088 — Metric `kind` in the catalog, and a filter on the values of a field

**Decided by:** Specification author (technical decision, FLU-11.1). **Date:** 2026-12-07. **Status:** accepted.

## Context

Ceyx, a consumer of the API, reported two points. First, `contracts/catalog.md` listed a metric
`class` (example `"additive"`). Menura's model description has no such member: it delivers
`kind` (`base`, `derived`, `context`). DIS-1.5 forbids Accipiter from adding what the model does
not declare. Second, dependent filters on a dashboard need the values of a field narrowed by the
other active filters, and DIS-5.3 only allowed narrowing by a text.

## Decision

- The catalog carries Menura's `kind` and no `class`. Additivity enters the catalog only once
  Menura's description delivers it; the request is forwarded to Menura.
- `POST /v1/values` accepts an optional `filter`, a Menura filter expression. Accipiter passes it
  through joined by `AND` with the text narrowing, never reading or rewriting it.

## Consequences

Both change parts of 0.8.0, which is not implemented or released yet, so no released contract
changes.
