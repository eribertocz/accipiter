# 0054 — `menura-core` from its repository, pinned by commit

**Decided by:** Maintainer, on the recommendation of the specification author (FLU-11.3). **Date:** 2026-11-30. **Status:** accepted.

## Context

0.3.0 compiles queries with `menura-core`. Menura publishes tags up to `v1.2.2`, but its workspace has
`publish = false`, so the crate is not on crates.io, the only source `deny.toml` allowed.

## Options

- A: depend on the public GitHub repository, pinned to the commit of `v1.2.2`, with that repository
  alone in `allow-git`.
- B: publish `menura-core` on crates.io first.

## Decision

A now; B later, when Menura is ready for third parties. A commit pin is as reproducible as a
registry version, and the allowlist keeps every other git source refused (TEC-2.4).
