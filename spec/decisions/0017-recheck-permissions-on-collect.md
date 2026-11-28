# 0017 — Permissions are checked again when a job is collected

**Decided by:** Specification author, approved by the maintainer. **Date:** 2026-11-28. **Status:** accepted.

## Context

Hours may pass between creating a job and collecting it, and the user's permissions may have been reduced.

## Options considered

- **Chosen:** Before delivering, the request is compiled again with the current token; if the key differs, the result is removed.
- Discarded: Delivering with the permissions of when it was created.

## Decision

Before delivering, the request is compiled again with the current token; if the key differs, the result is removed.

## Consequences

A result is never delivered with permissions the user no longer has.

## Rules affected

JOB-3.2.
