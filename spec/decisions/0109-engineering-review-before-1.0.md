# 0109 — An engineering review before 1.0.0

**Decided by:** Maintainer (scope, FLU-11.3). **Date:** 2026-12-14. **Status:** accepted.

## Context

The maintainer requires that Accipiter reach 1.0.0 with first-class architecture and software
engineering practices, verified rather than assumed. The existing gates check behavior, security
and compatibility. None of them examines the architecture and the practices as a whole. A
release-mode coverage check before 0.4.0 found rules without tests and a function of 0.3.0 that
was never implemented: gaps of that kind need a deliberate review to be found.

## Decision

- A new gate of RDM-3, **Engineering review** (RDM-3.3), covers architecture, engineering,
  evidence and operation.
- A full review, independent of the sessions that wrote the code, is required before 1.0.0, with
  no open finding.
- Lighter reviews before 0.5.0 and 0.10.0 find drift early.
- Reviews are written in `spec/reviews/<version>.md` (inside the specification scope). A finding is closed by a fix with a test, or
  by a decision of the maintainer that accepts it.

## Consequences

RDM-3 gains a gate and RDM-3.3. RDM-3.3 is a planning rule and enters the exempt list of the
coverage scope.
