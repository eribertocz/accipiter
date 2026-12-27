# 0133 — The summary of an expired day is signed, and its records are verified first

**Decided by:** Specification author (technical, FLU-11.3), 2026-12-25; that it enters 0.9.0, by the maintainer the same day. **Status:** accepted.

## Context

When a day of the audit log expires, its records are deleted and one summary per chain takes their
place (AUD-9.3). Until 0.8.0 the summary had no signature, and the records were deleted without being
checked. A security review of the platform found that both weaken what the seals protect (AUD-7).
This decision was published after 0.9.0, which corrects it.

## Decision

- **The summary is signed** with the key of the seals and names its chain and its period (AUD-9.3a).
  A summary that is not valid is a discrepancy of its own, `summary_signature`.
- **Verified before it is deleted** (AUD-9.9a). A chain that does not verify keeps its records and its
  receipts, and raises the alarm `audit_integrity_broken`. The other chains expire as always.
- **The summaries of earlier versions are not signed afterwards.** Nobody can say today that they are
  what was written, and a signature would say it.

## Rejected

- Accepting a summary without a signature when it is older than 0.9.0: its date would be its only
  proof, and whoever writes the summary writes the date.
- A key of its own for the summaries: one more secret for whoever installs, with the same custody.

## Consequences

An installation whose audit log had already expired in part gets `ACC_AUD_INTEGRITY_BROKEN` for those
chains, which delete no more records. The guide says to verify the whole log with 0.8.0 before the
update and to keep the answer. The threat model names both rules in its row 6.
