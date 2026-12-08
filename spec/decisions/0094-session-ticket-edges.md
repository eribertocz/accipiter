# 0094 — Edges of the ticket checks, the key history and the closed-session list

**Decided by:** Specification author (technical decision, FLU-11.1). **Date:** 2026-12-08. **Status:** accepted.

## Context

Issue #198, raised while implementing #197, lists seven points that SES-2.4, SES-2.9, SES-7.2 and
SES-7.3 left open. Each changes an answer the client sees, a stored byte, or what a replica
accepts:

- where the stale-list check goes among the checks of a ticket;
- what a failed read of an unknown `kid` answers;
- the form of `expires_at`;
- which objects are the closed-session document;
- an object that is listed but cannot be read;
- an invalid object in the key history;
- the edges of the time windows.

## Decision

- **Stale list first (SES-2.4, SES-7.3).** The check that the list of closed sessions is recent
  comes before every other check of a ticket. SES-7.3 says every request with a ticket fails, so
  a malformed or expired ticket also answers `ACC_SES_UNAVAILABLE` while the list is stale.
- **Unknown `kid`, durable place unreachable (SES-2.9).** The request fails with
  `ACC_OPS_STORAGE_UNAVAILABLE`, as a failed close does (SES-7.2). A valid ticket is not rejected
  as invalid because of an outage, and the client can try again.
- **`expires_at` (SES-7.2).** RFC 3339 in UTC with six fractional digits, the form of `signs_from`
  and of every other instant Accipiter writes. Every replica then writes the same bytes
  (ENG-4.1).
- **The closed-session document (SES-7.2).** It is a JSON object with exactly `expires_at`, in
  that form, and `session_id`, equal to the id of its key; its bytes need not be canonical.
  Requiring exact bytes would keep any object written in another member order forever, with no
  gain: the content is checked member by member.
- **Listed but unreadable (SES-7.2, SES-7.3).** The object counts as closed until a later read
  succeeds, and the poll counts as a read of the list because its listing succeeded. Failing safe
  keeps a closed ticket closed. Failing the whole poll would let one unreadable object stop every
  ticket after 60 seconds.
- **Invalid key record (SES-2.9).** It is ignored: no ticket verifies with it, and the start-up and
  the read of the history do not fail. A record is valid when it is the canonical document of
  `kid`, `signs_from` and `x`, and its `kid` is the thumbprint of its `x`. One bad object cannot
  stop a replica, and no ticket can verify with a key whose `kid` lies.
- **Edges (SES-2.9, SES-7.2).** Both windows end at the instant itself, as `exp` does under
  RFC 7519. At and after the limit, a retired key is unknown and an expired closed-session object
  is ignored.

## Consequences

Rules SES-2.4, SES-2.9, SES-7.2 and SES-7.3 change, and test cases 40 to 44 of `tickets.md` are
added. All of them belong to 0.4.0; no released contract changes.
