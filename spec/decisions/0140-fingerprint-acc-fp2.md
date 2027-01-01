# 0140 — A fingerprint that costs less per row

**Decided by:** the replacement, by the maintainer on 2026-12-30 (#586); the construction, by the specification author (technical decision, FLU-11.1). **Date:** 2027-01-01. **Status:** accepted.

## Context

`acc-fp1` takes about 50 microseconds for each row, and Ceyx, which computes it again in the
browser of each person, asked for at most 10 (#586). Almost all of it is HKDF-SHA-512, which makes 4096 bytes
with 64 chained HMAC.

Measured on one core of a Xeon at 2.8 GHz with AES instructions, with `aws-lc-rs` 1.19.0 and rows of 64, 256
and 1024 bytes, element hash and sum:

| Construction | 64 | 256 | 1024 |
|---|---|---|---|
| HKDF-SHA-512 (`acc-fp1`) | 51 µs | 45 µs | 84 µs |
| SHA-512, two AES-256-CTR streams joined by exclusive-or | 2.2 µs | 5.0 µs | 7.8 µs |
| SHA-384, one AES-256-CTR stream | 1.5 µs | 3.6 µs | 6.4 µs |

The machine was shared: the numbers compare the constructions, and the benchmark of the repository decides
whether the objective is met.

## Decision

- **SHA-384 of the row gives the key and the first counter of one AES-256-CTR stream** (RCP-3.3b). The sum
  LtHash32, the schema hash, the number of rows and the final SHA-256 stay as they were.
- **Security.** Two rows with the same element hash need two equal seeds of 384 bits, or two streams of one key
  that overlap: more than 2^180 work. The sum keeps the figure of its paper. The whole is worth what its last step
  is worth, the SHA-256 that closes it: 128 bits. So it was with `acc-fp1`; RCP-3.3 quoted only the figure of the
  sum, and now says both.
- **Old fingerprints are not converted** (RCP-3.4a). The receipts of earlier versions stay as they are, with their
  signature valid. Comparing two algorithms answers that it is not known, never that the results differ.

## Alternatives rejected

- **Two streams.** They add work and a construction that nobody published, and the whole is not worth more.
- **A seed of 256 bits.** It leaves no margin over the last step.
- **LtHash16.** It fails with 65 536 equal rows.
- **SHAKE256 or SHA-512 by blocks.** Estimated, not measured, at around 10 microseconds or more: no margin.
- **Keeping both algorithms.** It is what RDM-9 forbids before 1.0.0.

## Consequences

- `accipiter.receipt` goes to 1.1.0 without the pattern `^acc-fp1:`, and the session summary too: a receipt of
  0.10.0 is still read. The schema is published in a specification change of its own, once the code lists the
  contract as one minor version ahead.
- The entries of the cache change their form and are computed again once (CCH-4.2a).
- Ceyx receives the construction and the vectors on #586 before the release.
