# 0070 — Where the audit records of 0.3.0 are stored

**Decided by:** Specification author (technical decision, FLU-11.1). **Date:** 2026-12-03. **Status:** accepted.

## Context

AUD-1 puts the audit log in the durable place and AUD-3.5 fixes the profile of the 0.3.0 records,
but no rule named the objects that hold them. The layout is observable: `audit verify` (0.5.0)
and any operator tool read it. Found while preparing the audit issue of 0.3.0.

## Decision

| Rule | Change |
|---|---|
| AUD-3.5 | One object per record, `audit/<chain_id>/<seq>.json` with `<seq>` as 20 zero-padded decimal digits, holding the RFC 8785 canonical form, written only if absent |

## Consequences

Lexicographic order of the keys of a chain is the order of its records. A second writer of the
same position is rejected by the store, as AUD-1.3 requires.
