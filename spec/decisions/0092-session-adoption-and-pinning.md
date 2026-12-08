# 0092 — The shared adoption list, what a gone pin answers, the retry of SES-7.5 and the closed-session objects

**Decided by:** Specification author (technical decision, FLU-11.1). **Date:** 2026-12-08. **Status:** accepted.

## Context

Issue #191, raised while preparing the implementation issues of 0.4.0, found four points of the
session rules that could not be implemented without guessing (gaps 9, 13, 14 and 23), and one
recommended point:

- Each replica kept its own list of adopted publications in memory, so "the last publication
  adopted before that instant" (SES-4.1) depended on the replica and did not survive a restart.
- `ACC_SES_PINNED_STATE_GONE` (SES-7.4) had no exact triggers, and nothing said how it relates to
  `ACC_EXD_VERSION_EXPIRED` and `ACC_EXD_SOURCE_UNAVAILABLE` for a request with a ticket.
- The retry of SES-7.5 happens after the start record of REC-11.2, and nothing said what the
  audit log holds, which codes trigger it or which pin the receipt states.
- 0.4.0 is the first version that writes to the work place. OPS-2.5 says that its expiry is
  "applied by Accipiter", but the store interface offers no deletion and the closed-session
  objects had no layout, while version N and N+1 must read them (ADM-8.3).
- SES-6.4 had two alarm types (`publication_rejected`, `model_incompatible`) and no rule for
  choosing between them.

## Decision

- **Adoption list (SES-6.6, SES-4.1, SES-4.2, OPS-2).** One object per adopted publication in
  the durable place, `adoptions/<environment>/<manifest_id>.json`, holding `adopted_at`,
  `environment`, `manifest_id` and `published_at`, written only if absent after the steps of
  SES-6.2 and before the publication is served. The first replica's `adopted_at` wins because a
  second write is rejected and the stored object is kept. Objects are never rewritten or deleted.
  A session in the past may pin a publication that was replaced, as long as it has an entry and
  its retention allows it. A lookup by instant takes the greatest `adopted_at` not later than the
  instant, never `published_at`, because a session in the past must see what Accipiter served at
  that instant; ties go to the greater `manifest_id`, so the answer is deterministic.
- **Gone pin (SES-7.4, EXD-4.7).** For a request with a ticket the triggers are listed: model
  version not in the registry, `manifest_id` without an entry, manifest or catalog document
  missing, `readable_until` passed, and `ACC_EXD_VERSION_EXPIRED` from the executor, which the
  core answers as `ACC_SES_PINNED_STATE_GONE`. Only an answer that the object or version does not
  exist counts as gone; a store that cannot be reached keeps its own unavailable code
  (`ACC_EXD_SOURCE_UNAVAILABLE` and the circuit breaker for a data source,
  `ACC_OPS_STORAGE_UNAVAILABLE` for the durable place, `ACC_SES_UNAVAILABLE` for the Mergus
  catalog), so the client can try again with the same ticket. Withdrawal (SES-6.8, SES-6.9) is
  checked first. EXD-4.7 states the two cases in which the executor reports a version as expired.
  No new code is added.
- **Retry (SES-7.5, REC-11.2, AUD-3.5).** The only trigger is `ACC_EXD_VERSION_EXPIRED` at stage
  7, before any data left, and only when the current publication is no longer the pinned one
  (otherwise the retry would fail the same way). The first attempt ends with its own end record
  carrying that code; the retry keeps the `request_id`, the identity and the turn of stage 3,
  runs stages 4 to 10 again and writes its own start and end records. The audit record contract
  already allows several records with one `request_id`, so the link is a rule instead of a new
  field: an end record with `ACC_EXD_VERSION_EXPIRED` followed in its chain by a start record
  with the same `request_id` is the retry, and the last end record is the outcome. The receipt
  states the pin of the retry, which produced the result. There is no second retry.
- **Closed-session objects (SES-7.2, OPS-2.2, OPS-2.5).** One object per closed session in the
  work place, `closed-sessions/<session_id>.json`, holding `expires_at` and `session_id`, written
  only if absent. OPS-2.5 already requires Accipiter to apply the expiry of the work place, and
  other rules already remove work objects (REC-7.4, JOB-3.4), so Accipiter deletes: an expired
  object is ignored and deleted by the replica that finds it at a poll, and a failed deletion is
  retried at the next poll. The work-place store interface gains deletion from 0.4.0; the durable
  one still has none. The store's own expiry rule stays as the second barrier and MUST NOT be
  shorter than `sessions.max_duration_seconds`, or a closed ticket would be accepted again. An
  object whose content cannot be read still counts as closed (PRI-3).
- **Alarm (SES-6.4).** A failed adoption raises exactly one alarm: `model_incompatible` when only
  the validation of the active model fails, `publication_rejected` otherwise. The operator then
  knows whether the model or the publication needs attention. The `system` audit record stays
  `publication_rejected`. 0.3.0 keeps raising `publication_rejected` for every failure.

## Consequences

The adoption list is shared by replicas and survives restarts, so sessions in the past give the
same answer everywhere. Every trigger of `ACC_SES_PINNED_STATE_GONE` and of the retry is listed.
The audit record contract and the error registry do not change. The implementation adds a
deletion to the store interface of the work place only, and a deployment configures the store
expiry rule of `closed-sessions/` to at least the maximum session duration.
