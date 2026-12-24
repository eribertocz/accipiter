# 0107 — Audit and memory-budget keys become required with their rules

**Decided by:** Specification author (technical decision, FLU-11.1). **Date:** 2026-12-13. **Status:** accepted; for `limits.total_memory_budget`, replaced by 0128, which never requires it.

## Context

ADM-2.9 states its own principle: no key is required before the version that implements the rule
that requires or constrains it (RDM-4.3). Its 0.3.0 list broke that principle for three keys:

- `audit.sealed_key` and `audit.seal_signing_key` serve the encryption and the seals of the audit
  log (AUD-5, AUD-7), which enter in 0.5.0.
- `limits.total_memory_budget` serves the start-up memory check (LIM-2.6), which enters in 0.9.0.

0.3.0 and 0.3.1 shipped without requiring them, and nothing in them reads these keys. The review
of the installation guide (CIN-4.6, pull request #252) found the difference.

## Decision

- ADM-2.9 drops the three keys from the 0.3.0 list. `audit.sealed_key` and
  `audit.seal_signing_key` become required in 0.5.0, and `limits.total_memory_budget` in 0.9.0.
  Until then they are accepted and not read.
- The specification follows what shipped, because the shipped behavior is the one that obeys the
  principle of ADM-2.9. No code changes.

## Consequences

Only ADM-2.9 changes. The smallest configuration of `docs/installation.md` stays valid. A
deployment that already declares the three keys keeps working.
