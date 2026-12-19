# 0112 — Group commit of audit records

**Decided by:** Specification author (technical decision, FLU-11.1). **Date:** 2026-12-19. **Status:** accepted.

## Context

Finding F-05 of the audit of 2026-12-14 (#265): every record of a replica takes one lock and holds
it across a store write with a time limit of 30 s. A slow store stalls every request, and the
throughput is one record per round trip. AUD-6.3 allowed group commit (a MAY) without saying how
a group is stored or how long a request may wait.

Options considered:

1. Keep one object per record and write the records of a group in parallel. A record whose write
   fails is already hashed into its successors, so it must be written later at all costs, or the
   chain has a gap that verification reports as tampering.
2. One object per group. A failed write leaves no record confirmed, and the next group reuses the
   position, exactly as a failed record does today.

## Decision

Option 2 (AUD-6.3, AUD-6.5, AUD-6.6). One group in flight per chain; the next group fills while
it is written; a group is one object keyed by its first sequence number, holding the canonical
array of its records. The records, their hashes and their chain do not change, so receipts
(which link to a chain, a sequence number and a hash) and verification are unchanged. The objects
that 0.3.0 and 0.4.0 wrote, one record each, are read as groups of one, so a chain started by
0.4.0 and continued by 0.5.0 verifies (compatibility gate, ADM-8.3). A request waits at most
`audit.confirm_timeout_ms` for its record.

## Consequences

A slow store adds at most the confirmation limit to a request, and the throughput grows with the
size of the group instead of being one record per round trip. The rule is testable with a store
that answers slowly (finding F-30 named AUD-6.3 as untestable).
