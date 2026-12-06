# 0084 — Which response time the clock check of start-up reads

**Decided by:** Specification author (technical decision, FLU-11.1). **Date:** 2026-12-06. **Status:** accepted.

## Context

OPS-1.4 compares the clock of a replica with "the time in the responses of the issuers" at
start-up, without saying which time, which tolerance with several issuers, or what a response
without a time does (#168).

## Decision

- The time is the HTTP `Date` header (RFC 9110, section 6.6.1) of each issuer's discovery response
  at start-up.
- The tolerance is that issuer's clock tolerance (IDN-3.8).
- Above it, the alarm `clock_skew` (`spec/reference/alarms.md`). A response without a valid `Date`
  header is not compared and raises nothing.

## Consequences

The check reads one header that every HTTP server sends; it never blocks start-up.
