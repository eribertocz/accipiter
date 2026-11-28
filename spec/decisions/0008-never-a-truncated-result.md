# 0008 — Never a truncated result

**Decided by:** Maintainer. **Date:** 2026-11-28. **Status:** accepted.

## Context

A truncated result looks like a complete one, and the executor contract of Menura forbids it.

## Options considered

- **Chosen:** No door ever delivers a partial or truncated result: the complete result, an error, or a job.
- Discarded: Delivering it truncated and marked.

## Decision

No door ever delivers a partial or truncated result: the complete result, an error, or a job.

## Consequences

The MCP door returns a reference instead of rows when the result is large.

## Rules affected

REC-1.4, MCP-4.4.
