# 0029 — File and function size enforced by CI

**Decided by:** Maintainer. **Date:** 2026-11-28. **Status:** accepted.

## Context

A size target reviewed by hand erodes.

## Options considered

- **Chosen:** 400 lines per code file and 50 per function, enforced by CI; exceptions only in a file the maintainer owns; never over 600 lines.
- Discarded: A target reviewed by hand.

## Decision

400 lines per code file and 50 per function, enforced by CI; exceptions only in a file the maintainer owns; never over 600 lines.

## Consequences

Large files are split before they are merged.

## Rules affected

ENG-3.5.
