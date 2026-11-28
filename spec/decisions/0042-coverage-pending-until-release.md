# 0042 — Coverage of the version in progress is pending until release

**Decided by:** Specification author (technical decision, FLU-11.1). **Date:** 2026-11-28. **Status:** accepted.

## Context

The `rule-coverage` check (CFS-4.1, CIN-1) fails when a rule of the version's scope has no test.
A version's rules arrive over several pull requests. A blocking check on the whole scope would
therefore turn `main` red as soon as it is merged, and stay red until the last rule of the version
lands. The issue that builds the check would also depend on every other issue of its version,
including the release issue, which needs the check's traceability table. That is circular.

## Options considered

- **Chosen:** In pull requests, the uncovered rules of the version in progress are reported as
  pending. Citations of rules that do not exist, and uncovered rules of earlier versions, still
  fail. The release workflow fails on any uncovered rule of the version it releases.
- Discarded: Merging the check last. That leaves the version without the check while it is built,
  and keeps the circular dependency with the release issue.
- Discarded: An allowlist of rules in progress. Every merge would have to edit it by hand.

## Decision

CFS-4.5, as chosen. Two details that case writers need are also fixed:

- the names of the environment actions of CFS-3.2;
- the test names of rules with a letter suffix, with an optional framework prefix, in CFS-4.2.

ADM-2.11 now states that a report goes to standard output.

## Consequences

The conformance gate (RDM-3.1) is enforced where it belongs: at release (CIN-4.2). During
development, the pending list of each pull request shows how far the version has come.

## Rules affected

CFS-3.2, CFS-4.2, CFS-4.5, ADM-2.11, RDM-3.2.
