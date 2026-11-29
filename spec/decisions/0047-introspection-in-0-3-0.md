# 0047 — Introspection moves to 0.3.0

**Decided by:** Specification author (technical sequencing, FLU-11.1). **Date:** 2026-11-29. **Status:** accepted.

## Context

Introspection (IDN-9) authenticates Accipiter to the issuer with a client secret, named
`secret:<name>` and read from the secrets store (ADM-2.2). The secrets store arrives in 0.3.0
(`architecture/secrets-and-keys.md`). In 0.2.0 there is no place to read the secret from.

## Decision

IDN-9.1 to IDN-9.4 move from the 0.2.0 coverage scope to 0.3.0. Until then, an
`[identity.issuers.introspection]` table is a configuration problem with the message
`not yet available` (ADM-2.12), so a configured cut-off is never silently ignored. DPoP (IDN-10)
stays in 0.2.0.

## Consequences

0.2.0 has 109 rules and 0.3.0 has 202.
