# 0038 — The error-registry check enters 0.1.0

**Decided by:** Specification author (technical decision, FLU-11.1). **Date:** 2026-11-28. **Status:** accepted.

## Context

The conformance runner of 0.1.0 includes the `error-registry` check, which verifies that the
source code emits no code outside the registry. That check is ERR-1.2, which the coverage scope
placed in 0.3.0. RDM-3.2 says a rule enters a version when its function is implemented.

## Options considered

- **Chosen:** ERR-1.2 enters 0.1.0, together with its check.
- Discarded: Building the check in 0.1.0 and counting its rule in 0.3.0. The check would run for
  two versions with no rule in the scope behind it.
- Discarded: Postponing the check to 0.3.0. Configuration errors of 0.1.0 already emit codes.

## Decision

ERR-1.2 moves from the coverage scope of 0.3.0 to that of 0.1.0.

## Consequences

0.1.0 has 15 rules and 0.3.0 has 203. The rest of ERR stays in 0.3.0.

## Rules affected

ERR-1.2, RDM-3.2.
