# 0117 — `asked.filters` from the filter terms of Menura 1.6.0

**Decided by:** Specification author (technical decision, FLU-11.1). **Date:** 2026-12-20. **Status:** accepted.

## Context

AUD-4.1 and AUD-4.2 wrote the operator, the field and the value of each filter, but Accipiter has
no way to split a filter: the expression is Menura's (PRI-5), and `menura-core` 1.5.0 exposed no
list of its comparisons (#396, defect 1). Menura 1.6.0 (tag `v1.6.0`, commit `9ff29d35`,
2026-12-20) adds `filter_terms` to the compiled plan (PLN-9, compiled-plan contract 1.5.0), as
asked in menura#863: one term per comparison against a value, `{objects, operator, parameters,
inlined}`, pointing at the plan's bound parameters and never copying a value.

## Decision

- 0.5.0 pins Menura 1.6.0 (RDM-5.3), and 0.6.0 keeps it. Amended 2026-12-21: both pin the patch 1.6.2 (tag `v1.6.2`, commit `04a91693`); 1.6.1 and 1.6.2 only fix the packaging and signing of the 1.6.0 release, with no source change.
- `asked.filters` copies the terms, in order, as `{fields, operator, values, inlined}`
  (AUD-4.11): `fields` without the prefix `field:`; `values` read from the plan's `parameters` at
  the term's positions. A literal written inline has no position and is never written.
- Masking is per entry (AUD-4.12): if any field of the term is personal or undetermined, every
  value is masked. A function over a personal and a non-personal field is masked.
- The form is the same for the query and the SQL forms, because Menura gives the terms of both.
- `asked` stays an open object in the schema of `accipiter.audit_record`, so the contract version
  does not change.

## Rules

AUD-4.1, AUD-4.2, AUD-4.11, AUD-4.12, AUD-3.5, RCP-6.5a, RDM-5.
