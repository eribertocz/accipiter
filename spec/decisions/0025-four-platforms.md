# 0025 — Four platforms, as Menura

**Decided by:** Maintainer. **Date:** 2026-11-28. **Status:** accepted.

## Context

Menura and Mergus support four platforms, and Accipiter embeds Menura.

## Options considered

- **Chosen:** Linux x86-64, macOS x86-64, macOS ARM64 and Windows x86-64, with byte-identical results.
- Discarded: Linux only.

## Decision

Linux x86-64, macOS x86-64, macOS ARM64 and Windows x86-64, with byte-identical results.

## Consequences

Platform-dependent behavior is isolated in one component; CI runs on the four platforms.

## Rules affected

TEC-1.5.
