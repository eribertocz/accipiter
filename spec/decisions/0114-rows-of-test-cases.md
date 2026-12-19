# 0114 — Identifiers of test-case rows, their check, and when the case runner arrives

**Decided by:** Specification author (technical decision, FLU-11.1). **Date:** 2026-12-19. **Status:** accepted.

## Context

Finding F-15 of the audit of 2026-12-14 (#275): the conformance gate requires every row of the
"Test cases" tables (578 rows on 2026-12-19) to be a passing test, but nothing checks it, and one
test named after a rule stands for every row of that rule. `conformance/` holds no case, and CFS-4.2
requires a case for every rule the format can express. The finding asked to give rows stable
identifiers with a check, or to drop the case format.

## Decision

- Rows keep the number they already have in their `#` column, which is unique in each file; the
  identifier is the file path and that number (CFS-1.5). Nothing is renumbered.
- A Rust or Python test declares the rows it covers in a `Covers:` comment; a case lists them in
  `rows` (CFS-3.12, CFS-4.6). The `rule-coverage` check reads both.
- Required rows follow the treatment of rules (CFS-4.7). The rows of 0.1.0 to 0.4.0 are reported as
  pending until 0.5.0 is released, so that the work of covering them is planned in 0.5.0 instead of
  breaking every pull request the day the check lands.
- The case format is kept, not dropped: the engineering review of 1.0.0 requires the suite to run
  black-box against the release binary (RDM-3.3), and only cases give that. The runner enters in
  0.6.0, whose receipt verification and comparison are black-box by nature; cases for the rules of
  0.2.0 to 0.5.0 are written by 0.15.0 (CFS-4.8).

## Consequences

Coverage of the rows becomes mechanical. 0.5.0 carries an implementation issue that annotates the
existing tests and adds the missing ones for the rows of released versions.
