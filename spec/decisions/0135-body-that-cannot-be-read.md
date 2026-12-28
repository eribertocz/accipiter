# 0135 — A body that cannot be read closes the connection

**Decided by:** Specification author (technical decision, FLU-11.1), 2026-12-28. **Status:** accepted. Replaces the row "Body size in 0.2.0" of decision 0048.

## Context

The first run of the garbage requests found that a request whose body ends before the length it
announced, or breaks the form of the transfer, was answered 500 `ACC_INTERNAL` (#572). API-2.8 said
so, and TST-2.13 forbids it: the failure is of the client, and the metrics counted it as a failure of
Accipiter. A body over 1 MiB on a function that takes none had the same answer.

## Decision

- **A body that cannot be read:** the connection is closed without a response and the request is not
  processed, as API-2.12 already does with a body that is not complete in time.
- **A body over the limit:** `ACC_REC_REQUEST_TOO_LARGE` on every path, after the token.
- Both doors do the same (MCP-2.1).

## Alternatives rejected

- **400 with a code.** It would answer before the token is read, on paths that answer 401 without a
  valid token (API-2.9), and in most cases to a client that has already gone.
- **An exception in TST-2.13.** A code that means "Accipiter failed" would go on meaning something else.

## Consequences

- API-2.8 and API-2.12 change, with test cases 25 to 27 of `doors/api/transport.md`.
