# 0051 — Cases of serve, development mode and the simulator

**Decided by:** Specification author (technical decision, FLU-11.1). **Date:** 2026-11-30. **Status:** accepted.

## Context

Preparing #67 found 21 observable cases the rules left open (#70): required keys and messages of
the configuration report, the output of `serve`, the development warning and interface, the body
and answers of `POST /dev/token`, the claims of the test issuer, and the output of
`accipiter identity explain`.

## Decision

Every recommended reading of #70 is accepted and written into ADM-2.9, the message table of
`configuration.md`, API-2.2, IDN-12.4, IDN-12.7, IDN-12.8 and IDN-13.4. The check list of the
simulator gains `machine` and `sender` after `type`.
