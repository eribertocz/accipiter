# 0139 — What the last reviews of 0.10.0 change

**Decided by:** Specification author (technical decision, FLU-11.1). **Date:** 2026-12-30. **Status:** accepted.

## Context

Three independent readings of everything since 0.9.0, made on `8f3068bf` before the tag (the code, the
upgrade, and the guide with what is published), found no loss of data and no access that is not
checked. They found behavior that the rules did not say, or that the code does not do.

## Decision

- **One chain that cannot be read does not stop the forwarding of the others** (AUD-8.8), and the
  verification always covers it (AUD-8.3). Before, an object written by 0.4.0 or earlier, which 0.10.0
  does not read (decision 0134), stopped the forwarding of the whole audit log, and a range of days
  with only such objects answered `intact`. The expiry does not change: a day with a chain that does not
  verify never ends (AUD-9.9a). The guide says so, and says to move those chains apart before the
  upgrade; 0.9.0 still reads them.
- **Four keys of `[doors.api]` that no version reads are `not yet available`** (ADM-2.12), as `[jobs]`
  already is, so that no value is silently ignored. They arrive in 0.11.0.
- **`traceparent` is the remote parent of the span of the request** (REC-3.3). Its flag `sampled` decides
  nothing: otherwise a client would choose what the operator sees.
- **A streamed answer is counted when it ends**, with the outcome of its end (OPS-5.4).
- **Two promises of 0.10.0 pass to 0.11.0**, because what they need is not published: whether a metric
  adds (Menura 1.9.0) and the release sheet of C6 1.2 (`ornis-delivery`).

## Consequences

A configuration that has one of the four keys stops starting until it is removed: the notes of 0.10.0
say it. The corrections of the code are issue #587, merged before the tag.
