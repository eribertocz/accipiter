# 0009 — Object storage as the only store

**Decided by:** Maintainer. **Date:** 2026-11-28. **Status:** accepted.

## Context

Every additional server (cache server, relational database, queue) is one more thing to operate, secure and back up.

## Options considered

- **Chosen:** S3-compatible object storage is the only store, with conditional writes.
- Discarded: An in-memory state server.
- Discarded: A relational database.

## Decision

S3-compatible object storage is the only store, with conditional writes.

## Consequences

Rate and concurrency limits and shared executions are per replica; a closed ticket takes effect on other replicas within seconds.

## Rules affected

OPS-2, OPS-3.
