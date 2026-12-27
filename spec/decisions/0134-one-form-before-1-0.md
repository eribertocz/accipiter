# 0134 — One form before 1.0.0, and the user's data always passes

**Decided by:** Maintainer, 2026-12-27, for every project of the platform; how it applies to records that cannot be rewritten and to the error report, by the specification author (technical, FLU-11.3). **Status:** accepted.

## Context

Accipiter is before 1.0.0 and already carried code for its own earlier versions: a stored status
written in the form that 0.8.0 reads, and a test that runs two versions at once. Two rules asked for
it. CON-1.6 kept what was replaced for one more minor version, and ADM-8.3 made two consecutive
versions coexist, each reading what the other writes.

## Decision

- **Before 1.0.0, one form** (RDM-9.1): what is replaced is deleted in the same version, with
  everything that existed for it. The old form is an ordinary error that says the file, the line and
  what to write (ADM-2.11a).
- **From 1.0.0, compatibility within the major version** (RDM-9.2), with a warning, and a removal only
  in a major version, announced at least one minor version before.
- **Always** (RDM-9.3, RDM-9.4): the user's data passes to the new version, and what another project
  reads has a version of its own and never breaks without telling that project before.
- **What the audit log and the receipts hold cannot be converted.** They are signed, sealed or
  chained, and the owner of an old receipt is a digest that nobody can turn into the new form. They
  pass as they are, so the code that reads those forms stays (AUD-6.5, OPS-2.14b).
- **An upgrade before 1.0.0 stops the replicas** (ADM-8.3). Upgrading without stopping needs each
  version to write what the other reads, which is an old form kept alive. It returns at 1.0.0.

## Rejected

- Keeping the upgrade without stopping before 1.0.0: it contradicts the rule, and its only code of
  today served one pair of versions.
- Deleting the readers of old audit records and receipts: the user would lose data that they must keep.
- An error that knows the old name of a key: it is old code. The list of the keys that exist now says
  what to write, for a replaced key and for a misspelled one.

## Consequences

Issue #568 deletes, in 0.10.0, what exists only for compatibility. The guide of the upgrade says to
take a copy, stop every replica and start the new version; going back is restoring that copy.
CON-1.5, CON-1.6, ADM-8.3, TST-2.14, RDM-8.7, RDM-8.8, RDM-8.10, CIN-4.6 and the format of the session
ticket were corrected.
