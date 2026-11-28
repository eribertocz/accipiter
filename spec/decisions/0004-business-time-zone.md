# 0004 — Business time zone by default, never guessed

**Decided by:** Maintainer. **Date:** 2026-11-26. **Status:** accepted.

## Context

"Today" changes the figures, and two users must get the same number for the same question.

## Options considered

- **Chosen:** The business time zone is the default; a client may request another only if the deployment allows it. It is never deduced.
- Discarded: Time zone of the browser.
- Discarded: Time zone by location.

## Decision

The business time zone is the default; a client may request another only if the deployment allows it. It is never deduced.

## Consequences

The time zone is part of the session and of the receipt.

## Rules affected

SES-3.3.
