# 0027 — API description written first, as a contract

**Decided by:** Maintainer. **Date:** 2026-11-28. **Status:** accepted.

## Context

A description generated from code follows the code; a contract must lead it.

## Options considered

- **Chosen:** The OpenAPI 3.1 file is written by hand and checked against the code in both directions.
- Discarded: Generating it with `utoipa`.

## Decision

The OpenAPI 3.1 file is written by hand and checked against the code in both directions.

## Consequences

One more file to keep, and one dependency fewer.

## Rules affected

TEC-5.2, API-8.
