# 0037 — Tools for garbage requests and the bill of materials

**Decided by:** Specification author (technical decision, FLU-11.1). **Date:** 2026-11-28. **Status:** accepted.

## Context

TEC-5 left `cargo-fuzz` and the CycloneDX generator to verify. Facts checked on 2026-11-28:

- `cargo-fuzz`: rust-fuzz organization; 0.13.2 released on 2026-06-09; MIT OR Apache-2.0. Its README
  says it needs a nightly compiler and works only on x86-64 and AArch64 Unix-like systems, not on
  Windows. [Verified: crates.io API and github.com/rust-fuzz/cargo-fuzz, 2026-11-28]
- `cargo-cyclonedx`: CycloneDX organization (OWASP Foundation); 0.5.10 released on 2026-11-06;
  Apache-2.0. It writes CycloneDX 1.3, 1.4 or 1.5, in JSON or XML.
  [Verified: crates.io API and github.com/CycloneDX/cyclonedx-rust-cargo, 2026-11-28]

## Options considered

- **Chosen:** `cargo-fuzz`, run only by the nightly `fuzz` job of CI on Linux x86-64, with its own
  pinned nightly compiler. `cargo-cyclonedx`, writing CycloneDX 1.5 in JSON.
- Discarded: Running the fuzz job on every platform. `cargo-fuzz` does not support Windows. Garbage
  requests test the doors' parsing, which has no platform-specific code (TEC-1.7).
- Discarded: Another bill-of-materials format. CycloneDX is already named in CIN-4.

## Decision

As chosen. The nightly compiler is used only by the `fuzz` job. The build, the tests and the
release use the stable compiler of TEC-1.1.

## Consequences

The repository pins two compilers: stable for everything, and nightly for the fuzz job only. Both
are pinned in the repository or in CI (TEC-5.1).

## Rules affected

TEC-5, CIN-3 (job `fuzz`), CIN-4.
