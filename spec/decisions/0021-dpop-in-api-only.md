# 0021 — DPoP in the API door only

**Decided by:** Specification author, approved by the maintainer. **Date:** 2026-11-28. **Status:** accepted.

## Context

MCP does not define DPoP, and the ADBC driver cannot produce a new proof per request.

## Options considered

- **Chosen:** DPoP is supported in the API door only; mTLS is out of the MVP.
- Discarded: DPoP in the three doors.

## Decision

DPoP is supported in the API door only; mTLS is out of the MVP.

## Consequences

An issuer with mandatory DPoP serves API clients only.

## Rules affected

IDN-10.
