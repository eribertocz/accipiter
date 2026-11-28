# 0011 — JWS with Ed25519 for tickets, receipts and seals

**Decided by:** Specification author, approved by the maintainer. **Date:** 2026-11-28. **Status:** accepted.

## Context

Receipts must be verifiable by third parties with standard tools, in any language.

## Options considered

- **Chosen:** Tickets, receipts and seals are signed as JWS with Ed25519, one key per use.
- Discarded: COSE.
- Discarded: PASETO.
- Discarded: Formats of its own.

## Decision

Tickets, receipts and seals are signed as JWS with Ed25519, one key per use.

## Consequences

One family of formats in the whole of Accipiter; three keys to rotate.

## Rules affected

SES-2.1, RCP-4.1, AUD-7.2.
