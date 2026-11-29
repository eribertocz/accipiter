# 0043 — Contract values may name an engine

**Decided by:** Specification author (technical decision, FLU-11.1). **Date:** 2026-11-28. **Status:** accepted.

## Context

ENG-1.5 says that no crate other than an engine's executor names that engine. The receipt contract
names one, because its field `engine.dialect` takes the values `duckdb` and `clickhouse`. The type
that `accipiter-contracts` (#17) gives it, `enum Dialect { Duckdb, Clickhouse }`, therefore fails
the `boundaries` check (#11). Issue #28.

## Options considered

- **Chosen:** A type of `accipiter-contracts` may name an engine when the name is a value that a
  contract defines. Each such file is listed, one by one, in the allowed places of `boundaries`.
- Discarded: Allowing the whole `accipiter-contracts` crate. Future code there could name engines
  unnoticed.
- Discarded: Renaming the variants so that the check does not see them. That bypasses the rule
  instead of changing it, and the names stop stating their intent (ENG-3.6).

## Decision

ENG-1.5 states the exception. Today one file is allowed:
`crates/accipiter-contracts/src/documents/receipt.rs`.

## Consequences

The purpose of ENG-1.5 is kept: engine-specific behavior stays in the executors. Naming an engine
as a contract value is visible in review, because each new file needs its own entry in the check.

## Rules affected

ENG-1.5.
