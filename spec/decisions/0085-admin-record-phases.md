# 0085 — Start and end records of an administration action

**Decided by:** Specification author (technical decision, FLU-11.1). **Date:** 2026-12-06. **Status:** accepted.

## Context

ADM-1.2 records every administration action "before it is applied, and with its outcome
afterwards", but the record contract gave `phase` only to `request` records, and the 0.3.0 profile
of AUD-3.5 described one `admin` record with an outcome. The shape of the record written before
the action was not defined. Found while preparing the issue of the administration API.

## Decision

- An administration action that passes its checks has two `admin` records: a start record
  (`phase = "start"`, without `outcome`), which the store confirms before the action is applied,
  and an end record (`phase = "end"`) with its outcome.
- A rejected administration request keeps the single end record of AUD-2.2.

## Consequences

Administration follows the same start and end pattern as data requests (REC-11.2): no record, no
action (AUD-1.1, AUD-1.2).
