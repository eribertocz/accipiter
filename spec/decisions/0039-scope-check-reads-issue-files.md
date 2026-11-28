# 0039 — The scope check reads the files of the linked issue

**Decided by:** Specification author (technical decision, FLU-11.1). **Date:** 2026-11-28. **Status:** accepted.

## Context

The issues of 0.1.0 must create the workflows in `.github/workflows/`. CIN-3.1 and test case 2
of `continuous-integration.md` require that an implementation pull request which changes a
workflow fails the `scope` check. FLU-5.3 alone compares the branch only with the specification
scope, so it cannot both allow the first and forbid the second.

## Options considered

- **Chosen:** The `scope` check also compares the changed paths with the **Files** of the linked
  issue (FLU-4, item 7). A workflow may change only when its issue lists it.
- Discarded: Letting the maintainer create the workflows by hand. That moves code work to the
  maintainer, who has no terminal.
- Discarded: Exempting `.github/workflows/` until 0.1.0 is released. That leaves a gap exactly
  while the checks are being built.

## Decision

As chosen (CIN-3.5, CIN-3.6). The pull request names its issue with `Closes #<number>`.

## Consequences

FLU-3.5 ("a pull request changes only what its issue asks for") becomes a blocking check, not
only a review item. The issue body becomes an input of CI. The implementer could edit that body,
because it uses the same account (FLU-5.8). The review of the specification author compares
**Files** with the issue as it was created.

## Rules affected

CIN-3.5, CIN-3.6, FLU-3.5, FLU-5.3.
