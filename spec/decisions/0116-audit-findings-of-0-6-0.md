# 0116 — The specification findings of 0.6.0: owner digest, model size, coverage floor, rule size, testable rules

**Decided by:** Specification author (technical decision, FLU-11.1). **Date:** 2026-12-20. **Status:** accepted.

## Context

Five findings of the audit of 2026-12-14 are planned for 0.6.0 and need the specification first:
F-10 (#270), the owner digest of the durable place is an unkeyed hash of a guessable subject; F-24
(#284), ADM-3.1 counts characters and the door may read about 60 MiB; F-27 (#287), no coverage
gate, no documentation examples, no mutation testing; F-28 (#288), rules of many clauses, process
rules and dated status among the product rules, and `[To verify]` marks in delivered rules; F-30
(#290), ten rules with no observable criterion, one defense resting on a MAY.

## Decision

- **Owner digest (OPS-2.14 to OPS-2.14c).** HMAC-SHA-256 under a key of its own,
  `storage.owner_digest_key`, in the form `k1:<hex>`. The coexistence of two versions (ADM-8.3)
  forbids 0.6.0 from writing a form 0.5.0 cannot match, so 0.6.0 requires the key and reads both
  forms, and 0.7.0 writes the keyed form. Kept objects are never rewritten; the unkeyed ones leave
  with their audit period.
- **Model size (ADM-3.1a).** 10 MiB of decoded UTF-8 bytes; the body of a registration is read up
  to 21 MiB; both limits answer `ACC_REC_REQUEST_TOO_LARGE`, the code of REC-2.5.
- **Coverage (CIN-1.11, CIN-1.12, CIN-2.6).** A floor per crate, first set to the measured value and
  at least 75 for the eight core crates; one runnable example per library crate; mutation testing
  as a weekly report from 0.10.0.
- **Rule size and marks (CNV-2.4, CNV-2.5).** A rule is at most 2,000 characters; the four longer
  ones are split into lettered rules (ADM-2.9, AUD-3.5, EXD-2.4, SES-2.9), whose new identifiers
  enter 0.6.0, where their tests are written. No `[To verify]` stands in a delivered or exempt
  rule: the four that did are verified or restated (EXD-2.4b, IDN-3.11, TST-3.2, TEC-5).
- **Process and status.** `engineering/`, `roadmap.md` and `coverage/` are the process part of the
  specification and stay where they are, so that no identifier moves (CNV-2.1); the dated status of
  the neighbors leaves the roadmap for the dependency board and the hand-over.
- **Testable rules.** ADM-1.6, API-1.1, LIM-1.4, OPS-1.2, EXD-3.5, IDN-1.4, TST-1.1, ADM-2.5,
  IDN-4.3 and AUD-6.3 are restated with an observable criterion; IDN-4.3 is now a MUST NOT.

## Consequences

One implementation issue of 0.6.0 carries the code: the keyed digest and its key, the model size,
the coverage and example checks, the length and mark checks of `spec-structure`, and the tests of
the split and restated rules. The coverage floor may require new tests in a core crate below 75.
