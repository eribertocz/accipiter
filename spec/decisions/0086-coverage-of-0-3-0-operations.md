# 0086 — Operations rules in the coverage of 0.3.0

**Decided by:** Specification author (technical decision, FLU-11.1). **Date:** 2026-12-06. **Status:** accepted.

## Context

While preparing the last test issue of 0.3.0, five rules of `architecture/` listed in its
coverage could not get a meaningful test: OPS-3.3 needs session tickets (0.4.0); OPS-3.4 and
OPS-4.4 state architecture, with no observable behavior; OPS-2.5, OPS-3.1 and OPS-3.2 speak of a
work place, a daily quota and a cache that 0.3.0 does not have yet.

## Decision

- OPS-3.3 moves from the coverage of 0.3.0 to that of 0.4.0, the version of session tickets.
  0.3.0 is not released, so no released scope loses a rule (RDM-3.2).
- OPS-3.4 and OPS-4.4 leave the coverage of 0.3.0 and join `spec/coverage/exempt.md` (CFS-4.3),
  covered by review and the check `boundaries`.
- OPS-2.5, OPS-3.1 and OPS-3.2 gain an "In 0.3.0" sentence that states what 0.3.0 does, so that
  each has a test.
- The documentation that IDN-9.4 requires is a comment above `[identity.issuers.introspection]`
  in `spec/reference/configuration.md`, the reference every deployment configures from; the test
  of IDN-9.4 covers its first sentence.

## Consequences

Every rule left in the coverage of 0.3.0 can be tested against what 0.3.0 implements.
