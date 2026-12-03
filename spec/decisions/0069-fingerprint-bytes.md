# 0069 — The open bytes of `acc-fp1`

**Decided by:** Specification author (technical decision, FLU-11.1). **Date:** 2026-12-03. **Status:** accepted.

## Context

`acc-fp1` is defined byte for byte and its vectors are published, but RCP-3.3b left the byte
order of several fields, the type string of the schema hash and some value bytes open (#117).

## Decisions

| Gap | Decision | Rules |
|---|---|---|
| Byte order | Every multi-byte field in network order, except the LtHash32 lanes (little-endian); signed values in two's complement; counts and lengths unsigned, in bytes | RCP-3.3b |
| Type string of the schema hash | The RFC 8785 canonical JSON of the column object of `accipiter.result` without `name` and `nullable`, so every parameter enters | RCP-3.3b |
| Value bytes | `boolean` `0x01`/`0x00`; `time` and `interval` signed; `decimal` scale unsigned; a null list element is tag `0x00` | RCP-3.3 |

## Consequences

The reference vectors of #116 follow these rules. A later change needs a new prefix.
