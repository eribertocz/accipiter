# 0127 — Plain HTTP on one computer

**Decided by:** Specification author (technical, FLU-11.3), 2026-12-23; its version, 0.8.0, by the maintainer the same day. **Status:** accepted.

## Context

The trial door of `ornis` starts every service on one computer, for the person who sits at it, with
no certificate and no change to any trust store (`loopback_http` of the delivery contract C6 1.1).
Outside development mode Accipiter accepts only HTTPS addresses, and development mode is no answer:
it issues tokens to whoever asks.

## Decision

- **The address asks for it** (API-2.2a). Only `http://localhost:<port>` in `identity.resource` turns
  it on. No key of its own exists, against what #348 was first told: `loopback_http` is a yes or no
  that names no key, so `ornis` could not write one, and the address already is a deliberate choice.
- **Nothing outside the computer can be reached or can connect.** Every door listens on loopback and
  every issuer without HTTPS is on loopback, checked at start and at each connection (IDN-2.4c).
- **Nothing else is relaxed.** Tokens, scopes, audit log and receipts work as in any installation.
  Accipiter uses no cookies (IDN-1.6), so a page of another site has nothing of the person to send.

## Rejected

- `http://` to any address of the local network: another computer could read the tokens.
- Development mode without its issuer: it would mix two things that must stay apart.

## Consequences

Whoever can run programs on that computer as another user could take the port before Accipiter
starts. It is accepted for a trial, and the guide says that other people need an installation with HTTPS.
