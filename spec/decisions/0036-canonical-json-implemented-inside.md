# 0036 — Canonical JSON (RFC 8785) implemented inside Accipiter

**Decided by:** Specification author (technical decision, FLU-11.1). **Date:** 2026-11-28. **Status:** accepted.

## Context

Receipts, audit records, the canonical form of a request and the comparison of conformance cases
use canonical JSON (RFC 8785). TEC-4 left open whether a crate meets TEC-2.1.

Facts checked on crates.io and GitHub on 2026-11-28:

| Crate | Latest release | Maintained by | Downloads |
|---|---|---|---|
| `serde_json_canonicalizer` | 0.4.1, 2026-10-13 | One person | 21.4 million |
| `serde_jcs` | 0.4.0, 2026-11-22 | One person | 7.2 million |
| `json-canon` | 0.1.3, 2023-05-13 | One person | 0.7 million |

No other RFC 8785 crate is maintained by a foundation or an organization with a dedicated team.
[Verified: crates.io API and GitHub repositories of the three crates, 2026-11-28]

## Options considered

- **Chosen:** Implement RFC 8785 inside Accipiter (TEC-2.2), over the `serde_json` value model,
  tested against the examples of RFC 8785.
- Discarded: `serde_json_canonicalizer`. It is active and widely used, but one person maintains
  it, so it fails TEC-2.1 criterion 1. Abandoning it would not affect the whole ecosystem.
- Discarded: `serde_jcs` and `json-canon`, for the same reason; `json-canon` also fails criterion 2.

## Decision

Canonical JSON is implemented inside Accipiter, in `accipiter-contracts`, and tested against the
examples of RFC 8785. Its own code covers only the RFC 8785 rules: the order of object members,
string escaping and number serialization. JSON parsing stays with `serde_json`.

## Consequences

One more small component to maintain. Number serialization (the ECMAScript form) is the delicate
part, and the RFC 8785 examples cover it. No dependency is added.

## Rules affected

TEC-4.
