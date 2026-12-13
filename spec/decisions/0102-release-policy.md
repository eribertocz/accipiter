# 0102 — Release policy

**Decided by:** Maintainer (scope and release, FLU-11.3). **Date:** 2026-12-13. **Status:** accepted.

## Context

The roadmap said what each version holds and which gates it must pass, but not when a version
ships, what happens to an unfinished item, or what a patch may carry. Requests from Menura and
Mergus (engine pins, contract versions) had no rule for which release takes them.

## Decision

The maintainer set eleven rules, recorded as RDM-8.1 to RDM-8.11:

- one theme per minor version;
- a target date that moves later only for a defect that would make the release unsafe, and earlier when the whole theme is complete;
- only complete items ship, and finished work waits on `main`;
- a freeze week before the target date;
- patches carry fixes only;
- no maintenance branches;
- breaking changes only in major versions;
- requests from other projects go into the next planned release;
- release notes for users;
- the roadmap row matches what shipped.

How the specification author fitted them to the rules already there:

- **Before 1.0.0.** RDM-1.1 and CON-1.5 already let a minor version change a contract before 1.0.0, as semantic versioning allows for 0.x. RDM-8.8 keeps that: "major versions only" binds from 1.0.0, and before it a contract change is announced in the roadmap and in the release notes.
- **Gates.** The target date decides when a version ships and with what. The gates (RDM-3) and CIN-4.2 still decide whether it may ship. An item whose gate fails is an unfinished item and moves to the next version.
- **Dependencies.** RDM-5.1 used to hold a whole version until a dependency was published. It now moves only the item that needs the dependency (RDM-8.2, RDM-8.9). RDM-5 gains a table of the Menura and Mergus versions of each Accipiter version.
- **Coverage scope.** RDM-8.11 also covers `spec/coverage/<version>.md`, because the conformance gate reads it.
- **Shipping early.** The maintainer added on 2026-12-13 that a version whose whole theme is complete and whose gates pass MAY ship before its target date. The date is a limit, not a wait.
- **Target date of 0.4.0.** 2027-01-08, with the freeze from 2027-01-01. The specification author recommended this date and the maintainer accepts it by merging this change. Later dates are set when the previous version ships.

## Consequences

- An item of 0.4.0 that is not merged, tested and documented by 2026-12-31 moves to 0.5.0. Examples are the Mergus v0.7.0 pin, DuckDB 2.0.1 through Menura 1.5.0, and the SQLite catalog.
- In the freeze week, specification sessions merge no new rule, and implementation sessions merge only fixes.
- CIN-4.2 adds the roadmap and coverage conditions, and allows a patch only under RDM-8.6.

## Rules affected

RDM-8.1 to RDM-8.11 (new), RDM-5.1, RDM-5.2, CIN-4.2.
