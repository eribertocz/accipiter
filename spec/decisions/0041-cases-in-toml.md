# 0041 — Conformance cases in TOML; YAML only in CI scripts

**Decided by:** Specification author (technical decision, FLU-11.1). **Date:** 2026-11-28. **Status:** accepted.

## Context

CFS-2 and CFS-3 wrote conformance cases in YAML. The runner (`accipiter-conformance`) is Rust, and
it would need a YAML crate that meets TEC-2.1. Facts checked on 2026-11-28:

| Crate | State |
|---|---|
| `serde_yaml` | Archived by its author in 2024; "no longer maintained" |
| `serde_yml` | Archived in 2026; RUSTSEC-2025-0068, "unsound and unmaintained" |
| `yaml-rust` | RUSTSEC-2024-0320, "unmaintained" |
| `yaml-rust2` | Maintained by one person; its README says it receives "only basic maintenance" |
| `serde_norway`, `serde-saphyr` | Maintained by one person each |
| `saphyr`, `saphyr-parser` | A GitHub organization, without a stated foundation or dedicated team |

[Verified: crates.io API, GitHub repositories and github.com/rustsec/advisory-db, 2026-11-28]

None meets TEC-2.1. Writing a YAML parser inside Accipiter (TEC-2.2) would be large, and YAML adds
nothing the cases need.

## Options considered

- **Chosen:** Cases in TOML. `toml` is already approved (TEC-3), and TOML expresses the case
  format: tables, arrays of tables for the steps, and inline tables for `expect`.
- Discarded: JSON. Possible with `serde_json`, but harder for a person to read and to review.
- Discarded: Implementing YAML inside Accipiter.

The OpenAPI description stays in YAML, because it is the usual form of that standard and only CI
reads it. The check scripts under `scripts/ci/` may therefore use `PyYAML`, maintained by the YAML
project, and `jsonschema`, which `scripts/check_examples.py` already uses, both pinned exactly
(TEC-5.4). They are tools, never shipped.

## Decision

As chosen: CFS-1.1, CFS-2 and CFS-3 use TOML, and TEC-5.4 is added.

## Consequences

No case exists yet, so nothing migrates.

## Rules affected

CFS-1.1, CFS-2, CFS-3, TEC-5.4.
