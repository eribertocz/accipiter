# 0085 — Administration records and the codes of `check --connect`

**Decided by:** Specification author (technical decision, FLU-11.1). **Date:** 2026-12-06. **Status:** accepted.

## Context

ADM-1.2 records every administration action "before it is applied, and with its outcome
afterwards", but the record contract gave `phase` only to `request` records, and the 0.3.0 profile
of AUD-3.5 described one `admin` record with an outcome. The shape of the record written before
the action was not defined. ADM-2.4a also left the code of each failed target of
`accipiter check --connect` to "the rule of that check", which several targets do not name. Both
were found while preparing the issue of the administration API.

## Decision

- An administration action that passes its checks has two `admin` records: a start record
  (`phase = "start"`, without `outcome`), which the store confirms before the action is applied,
  and an end record (`phase = "end"`) with its outcome.
- A rejected administration request keeps the single end record of AUD-2.2.
- `asked.action` is the `operationId` of the route in the OpenAPI document and `asked.target` the
  value of its path parameter, absent for a route without one: a closed list that already exists.
- `check --connect` names one code per target: `ACC_IDN_KEYS_UNAVAILABLE` (issuer),
  the source-unavailable code of the executor (data source), `ACC_AUD_UNAVAILABLE` (audit log),
  `ACC_OPS_STORAGE_UNAVAILABLE` (seals, work storage), `ACC_OPS_SECRETS_PERMISSIONS` or else
  `ACC_OPS_SECRET_INVALID` (secrets), `ACC_REC_NO_ACTIVE_MODEL` (active model) and
  `ACC_REC_NO_DATA_PUBLICATION` (publication). Each check only reads.

## Consequences

Administration follows the same start and end pattern as data requests (REC-11.2): no record, no
action (AUD-1.1, AUD-1.2). Every line of `check --connect` carries a code of the registry
(ERR-1.1).
