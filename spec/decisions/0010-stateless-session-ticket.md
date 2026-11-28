# 0010 — Session without server state

**Decided by:** Specification author, approved by the maintainer. **Date:** 2026-11-28. **Status:** accepted.

## Context

Any replica must serve any request, and a session store would be shared state on the request path.

## Options considered

- **Chosen:** The session is a signed, self-contained ticket, plus a list of closed tickets.
- Discarded: A session store.

## Decision

The session is a signed, self-contained ticket, plus a list of closed tickets.

## Consequences

A session cannot be modified, only renewed; closing is effective within the polling interval.

## Rules affected

SES-1.6, SES-7.2.
