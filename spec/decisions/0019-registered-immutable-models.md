# 0019 — Models are registered as immutable copies

**Decided by:** Specification author, approved by the maintainer. **Date:** 2026-11-28. **Status:** accepted.

## Context

An active model that can change underneath makes every past result unrepeatable.

## Options considered

- **Chosen:** An administrator registers a model version; Accipiter keeps its own immutable copy, identified by `model_hash`.
- Discarded: Reading the repository of the model.
- Discarded: Reading a live folder.

## Decision

An administrator registers a model version; Accipiter keeps its own immutable copy, identified by `model_hash`.

## Consequences

Any past query can be repeated with the exact model; registered versions are kept as long as the audit log.

## Rules affected

ADM-3.1.
