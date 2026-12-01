# 0055 — Requests, error messages and result types of 0.3.0

**Decided by:** Specification author (technical decision, FLU-11.1). **Date:** 2026-11-30. **Status:** accepted.

## Context

The review of the 0.3.0 scope found three gaps that would make the first implementers invent
observable behavior: no fixed message for the codes 0.3.0 emits, no order for the checks of
stage 1, and no column type vocabulary or JSON form for every type of `accipiter.result`.

## Decisions

| Gap | Decision | Rules |
|---|---|---|
| Messages of the 0.3.0 codes | Added to the ERR-1.10 table. The exact identity codes of introspection need none (IDN-11.4) | ERR-1.10 |
| A `REXE` code raised by Accipiter's executor | `source = "menura"`, a fixed message and a class per code: `REXE-01` `result_limit`, `REXE-02` `timeout`, `REXE-03` and `REXE-04` `unavailable` | ERR-1.3 |
| The value of `retry_after_seconds` | Seconds until the limit admits the request for `rate_limited`; 30 for `unavailable` unless the code's rule says otherwise; also `Retry-After` | ERR-2.4 |
| The order of stage 1 | Size, JSON, `contract` and `contract_version`, unknown fields in lexicographic order, field types, query or sql, fields of later versions; each with its `location` | REC-2.3 |
| Accepted `contract_version` | `1.0.0` up to the highest published `1.x.y` | REC-2.3, CON-1.4 |
| `session`, `idempotency_key`, `allow_background = true` in 0.3.0 | `ACC_NOT_YET_AVAILABLE` on the field, naming the version | REC-2.3 |
| Column types of `accipiter.result` | The `kind` of Menura's logical type (CAT-4.1) with its parameters and `nullable`; one JSON form per type, aligned with EXE-3 | `contracts/result.md` |

`accipiter.result` stays at 1.0.0: its schema already allows members it does not name in a column,
and `type` keeps its type (a string), so no schema change is needed.

## Consequences

The ERR-1.10 table now lists codes the code does not emit yet. The `err_1_5` test of
`accipiter-contracts` must compare each implemented code with its row instead of requiring one row
per implemented code; that change comes first, in its own implementation issue.
