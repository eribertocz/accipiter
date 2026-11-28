# 0012 — Result fingerprint with LtHash32

**Decided by:** Specification author, approved by the maintainer. **Date:** 2026-11-28. **Status:** accepted.

## Context

The fingerprint must not depend on row order or batches, and must be computed in constant memory while data streams.

## Options considered

- **Chosen:** LtHash32 over canonically encoded rows; the maximum of rows of any result is lower than 2^32.
- Discarded: Exclusive-or of row hashes.
- Discarded: Plain addition of row hashes.
- Discarded: Sorting the row hashes.

## Decision

LtHash32 over canonically encoded rows; the maximum of rows of any result is lower than 2^32.

## Consequences

LtHash32 is implemented inside Accipiter and tested against the reference vectors.

## Rules affected

RCP-3.
