# 0035 — What 0.2.0 and 0.3.0 need to stand on their own

**Decided by:** Specification author; to be confirmed by the maintainer. **Date:** 2026-11-28. **Status:** accepted.

## Context

Assigning every rule to exactly one version showed that 0.2.0 had no door through which to accept or reject a request, and that 0.3.0 had no way to receive a model or a publication.

## Options considered

- **Chosen:** The transport of the API door enters 0.2.0. Registering and activating a model, and adopting one publication at start-up over live sources, enter 0.3.0. Sessions, the adoption cycle and pinned reads stay in 0.4.0; rehearsal, rollback and withdrawal stay in 0.12.0.
- Discarded: Leaving those rules in the versions of their files (0.3.0, 0.4.0 and 0.12.0).
- Discarded: Test-only shortcuts that bypass the rules.

## Decision

The transport of the API door enters 0.2.0. Registering and activating a model, and adopting one publication at start-up over live sources, enter 0.3.0. Sessions, the adoption cycle and pinned reads stay in 0.4.0; rehearsal, rollback and withdrawal stay in 0.12.0.

## Consequences

0.2.0 and 0.3.0 are slightly larger; no version delivers a function that breaks a rule that applies to it (RDM-4.3).

## Rules affected

RDM-2, RDM-3.2.
