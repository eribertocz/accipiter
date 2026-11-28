# 0016 — Moving to background restarts; lanes do not borrow

**Decided by:** Specification author, approved by the maintainer. **Date:** 2026-11-28. **Status:** accepted.

## Context

A long query that keeps a process of the interactive lane delays the dashboards that lane exists for.

## Options considered

- **Chosen:** A query that moves to background starts again in the background lane; no lane uses the processes of another.
- Discarded: Continuing the query where it was.
- Discarded: Borrowing processes between lanes.

## Decision

A query that moves to background starts again in the background lane; no lane uses the processes of another.

## Consequences

Work already done is lost in that case; capacity per lane is predictable.

## Rules affected

JOB-4.3, LIM-2.5.
