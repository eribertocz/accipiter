# 0028 — A `ports` crate and a separate worker binary

**Decided by:** Specification author, by delegation. **Date:** 2026-11-28. **Status:** accepted.

## Context

The core must be testable without infrastructure, and the worker process must receive as little as possible.

## Options considered

- **Chosen:** Interfaces live in the crate `accipiter-ports`; worker processes are a separate binary.
- Discarded: Interfaces inside the core.
- Discarded: A single binary.

## Decision

Interfaces live in the crate `accipiter-ports`; worker processes are a separate binary.

## Consequences

Twenty-one crates with a one-way dependency graph checked by a test.

## Rules affected

ENG-2.
