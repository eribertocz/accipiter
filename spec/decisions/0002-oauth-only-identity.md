# 0002 — OAuth 2.1 and OpenID Connect only

**Decided by:** Maintainer. **Date:** 2026-11-26. **Status:** accepted.

## Context

The company already has identity providers; a second user store would be a second place to attack and to keep in step.

## Options considered

- **Chosen:** Only OAuth 2.1 and OpenID Connect, with several issuers and a scope ceiling per issuer. No users, passwords or cookies.
- Discarded: Users and passwords of its own.
- Discarded: API keys.

## Decision

Only OAuth 2.1 and OpenID Connect, with several issuers and a scope ceiling per issuer. No users, passwords or cookies.

## Consequences

Every client must obtain an access token; development needs the test issuer of IDN-12.

## Rules affected

IDN.
