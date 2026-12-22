# 0119 — How verification reports seal copies and time stamps

**Decided by:** Specification author (technical decision, FLU-11.1), on spec-defect #436. **Date:** 2026-12-21. **Status:** accepted.

## Context

OPS-2.12 and AUD-7.8 asked verification to report seal copies and time stamps, but AUD-8.3a and
AUD-8.4a gave them no place, the alarms did not say how they name a service or close, and the
code of a copy that shares credentials was not stated.

## Decision

- Time stamps never change `status`: the Verify answer gains `timestamps` (`invalid`, `missing`,
  each `{seal_seq, service}`, sorted), and the command prints `timestamp_invalid` and
  `timestamp_missing` lines, with the exit status unchanged.
- Two kinds, `seal_copy_mismatch` and `seal_copy_missing`, checked after `seal_chaining`. A seal
  missing from the seals place is read from the copy for the other checks, and the loss is still
  reported. "Older than one seal interval" uses the reader's clock. The command reads the copy.
- The alarms keep the form of OPS-5.7; the service and the cause go only to the technical log.
  Each closes when a round succeeds for every service, or leaves no seal missing from the copy.
- A copy sharing credentials, a bucket or a directory tree with another place:
  `ACC_OPS_SEALS_NOT_SEPARATE`.

## Rules

AUD-7.8, AUD-8.3a, AUD-8.4a, OPS-2.12.
