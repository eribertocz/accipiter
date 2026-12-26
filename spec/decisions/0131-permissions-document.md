# 0131 — The permissions document of Menura 1.9.0

**Decided by:** Maintainer (scope, FLU-11.3), with the agreement of the platform of 2026-12-25 and the answer of Menura of 2026-12-26. **Date:** 2026-12-26. **Status:** accepted.

## Context

Decision 0130 left access by group as versions of the model. The platform agreed since then that
permissions live in a document of their own, `menura.permissions`, which Ceyx writes and Accipiter
stores and activates. Menura specified it (menura#1090, `spec/contracts/permissions.md`) for its
1.9.0, planned for 2027-04-30, and answered what was open: a group adds rows only where the `access`
of a table names it, a group that the document does not name adds nothing, and a document that would
open a table in silence does not load.

## Decision

- **When:** in the first minor version of Accipiter after Menura 1.9.0 is released (RDM-5.3), after
  1.0.0 by the present dates. Until then permissions are written in the model, and what decision
  0130 plans for 0.12.0 stays.
- **Kept like a model:** Accipiter stores each document whole and never changes it. It is activated
  apart from the model, only over the version expected, with the second approval when the
  configuration requires it.
- **A session does not pin it** (SES-1.2): every request uses the active document, so taking access
  away from a group reaches the open sessions as soon as every replica reads the change (ADM-3.5).
- **It never opens by failing:** if the active document does not load with the model that a session
  pins, the request fails. No request runs without the document while one is active.
- **What identifies a model does not depend on it.** Menura computes `model_hash` over the model
  joined with the permissions (PRM-3.6), so it changes with every change of permissions. The version
  that is registered, that a ticket pins and that two receipts compare is therefore the hash of the
  model alone (ADM-3.2); the hash of the document is a value apart.
- **The receipt and the audit log** state the hash of the document, `inputs.permissions` of the
  audit record of Menura. The receipt of the user shows no group and no condition (RCP-1.4).
- **The joint change of decision 0130 covers three things** from then on: data, model and
  permissions, because a condition can read a column that was renamed.
- **The step from the model to the document is one action** that replaces both and ends the sessions
  that pin a model with permissions inside: Menura refuses the two together (`EPRM-04`).

The rules are written when that version is specified. No rule changes now.

## Alternatives rejected

- **Pinning the document in the session:** a group that lost its access would go on seeing the data
  up to the longest duration of a session, 24 hours by default (SES-3.6).
- **Taking the joined hash as the version of the model:** every change of permissions would be another
  model for the open sessions, and a receipt would tell the user that the model changed.

## Consequences

- RDM-5 and RDM-7 gain a row.
- A group is named by an identifier that does not change, not by its name: roles are compared as
  exact text (IDN-7), and Ceyx and Accipiter read the same one.
- The cache needs no change: its key comes from the plan, which carries the conditions (PRM-3.6).
