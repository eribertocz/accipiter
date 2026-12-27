# 0134 — One form before 1.0.0, and the user's data always passes

**Decided by:** Maintainer, 2026-12-27, for every project of the platform; the form of the error report, by the specification author (technical, FLU-11.3). **Status:** accepted.

## Context

Accipiter is before 1.0.0 and already carried code for its own earlier versions: a stored status
written in the form that 0.8.0 reads, a test that runs two versions at once, and the readers of the
audit records of 0.4.0 and of the receipt owners of 0.6.0. Two rules asked for
it. CON-1.6 kept what was replaced for one more minor version, and ADM-8.3 made two consecutive
versions coexist, each reading what the other writes.

## Decision

- **Up to 1.0.0, itself included, one form, with no exception** (RDM-9.1): 1.0.0
  keeps nothing of 0.x, and what is replaced is deleted in the same version, with everything that
  existed for it. The old form is an ordinary error that says the file, the line and what to write
  (ADM-2.11a).
- **After 1.0.0, compatibility within the major version** (RDM-9.2), with a warning, and a removal only
  in a major version, announced at least one minor version before.
- **Each major version starts again** (RDM-9.2, RDM-9.4): 2.0.0 deletes all that was old, accepts one
  version of each contract, and deletes the compatibility tests of 1.x.
- **Always** (RDM-9.3, RDM-9.4): the user's data passes to the new version, and what another project
  reads has a version of its own and never breaks without telling that project before.
- **No exception for stored data.** The readers of the audit records of 0.4.0 and earlier, and of the
  receipt owners of 0.6.0 and earlier, are deleted too (AUD-6.5, OPS-2.14b). The data of 0.9.0, the
  previous version, passes to 0.10.0 as it is, because its form does not change. A later change of a
  stored form needs a decision first, which says how that data passes (RDM-9.3).
- **An upgrade before 1.0.0 stops the replicas** (ADM-8.3). Upgrading without stopping needs each
  version to write what the other reads, which is an old form kept alive. It returns at 1.0.0.

## Rejected

- Keeping the upgrade without stopping before 1.0.0: it contradicts the rule, and its only code of
  today served one pair of versions.
- Keeping those readers because the records are signed and cannot be converted: the maintainer
  confirmed that before 1.0.0 there is no backward compatibility, with no exception.
- An error that knows the old name of a key: it is old code. The list of the keys that exist now says
  what to write, for a replaced key and for a misspelled one.

## Consequences

Issue #568 deletes, in 0.10.0, what exists only for compatibility. The guide of the upgrade says to
take a copy, stop every replica and start the new version; going back is restoring that copy. What an
installation of 0.4.0 or earlier left in the audit log, and of 0.6.0 or earlier in the receipts, stays
intact in its place, but 0.10.0 does not read it: such an audit chain does not verify, and such a
receipt answers as nonexistent. The release that wrote it, up to 0.9.0, reads it over a copy. The guide
and the notes say so.
CON-1.5, CON-1.6, ADM-8.3, AUD-6.5, OPS-2.14 to OPS-2.14c, TST-2.14, RDM-8.7, RDM-8.8, RDM-8.10, CIN-4.6 and the format of the session
ticket were corrected.
