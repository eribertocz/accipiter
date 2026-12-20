# Status of the project

Kept by the specification author (FLU-12.5) and read first by every specification session
(FLU-12.9). It holds no rules.

## Neighbors (RDM-5.5), read on 2026-12-19

| Neighbor | Last release | Read from | What the next version of Accipiter (0.5.0) needs from it | Released? |
|---|---|---|---|---|
| Menura | v1.5.0, commit `7763df36` | Tag of the repository; roadmap `spec/07-roadmap.md` | `dependencies` of a model (RDM-5, row 0.5.0), available since Menura 1.2.0 | Yes |
| Mergus | v0.7.0 (2026-12-13), commit `c0279481` | Tag of the repository; `CHANGELOG.md` at the tag; roadmap `spec/roadmap.md` | Personal-data labels per column in the manifest (MG-REQ-1037, Mergus phase 0.6) | Yes, since v0.6.0 |
| Ornis | None: no tag yet; main at `a564cda` (2026-12-19) | Repository main: `spec/delivery/`, `spec/platform/open-requests.md`, `spec/requests/c6-1.0.md`, `spec/roadmap.md` | The delivery contract C6 1.0 and the check `ornis-delivery` (its 0.1.0). Ornis 0.3.0 (one computer) needs Accipiter 0.5.0; Ornis 0.5.0 needs Accipiter 0.12.0 | No |

Next on the neighbors' roadmaps: Ornis 0.1.0 (C6 published, `ornis-delivery`); Menura 1.6.0 (Layer 2 joins), target 2027-01-31; Mergus phase
0.8 (run unattended). The release pages could not be read from the session tools; the tags,
the changelog and the roadmaps were.

## In progress

- Version 0.4.0 released (tag `v0.4.0`, 2026-12-18).
- Version 0.5.0 (full audit log) planned on 2026-12-19; on 2026-12-20 its target date moved from 2027-02-12 to
  2026-12-25: implementation from 2026-12-20 until 2026-12-24, freeze on 2026-12-25
  (decided by the maintainer on 2026-12-20; from 0.6.0, RDM-8.12). It needs Menura 1.5.0 (released) and Mergus v0.7.0, manifest contract 1.3.0
  (released). If Menura 1.6.0 is released before 0.5.0 ships, 0.5.0 adopts it (RDM-5.3).

### Plan of 0.5.0

Specification first, one `spec/<topic>` pull request each; then the implementation issues, one
session at a time.

| Step | Work | Issue |
|---|---|---|
| 1 | Target date and neighbors of 0.5.0 | #337 |
| 2 | Group commit of audit records and the longest wait for a record (F-05) | #265 |
| 3 | Engine messages in the restricted log (F-06) | #266 |
| 4 | Exemptions that name real checks; isolation and property tests out of the exemptions (F-20, F-14) | #280, #274 |
| 5 | Stable identifiers of "Test cases" rows and their check (F-15) | #275 |
| 6 | Threat model and one attack catalog across components (F-18) | #278 |
| 7 | Scheduled jobs of CIN-2 and the fuzz target (F-19) | #279 |
| 8 | Personal-data marks from the `pii` member of the manifest (AUD-4.5) | — |
| 9 | Storage places on a local directory (decision 0111) | #338 |
| 10 | Remaining open verifications of `behavior/audit/` (AUD-7.5, AUD-8.6) | — |
| 11 | Trusting an issuer certified by an authority of the operator: `tls_trust_bundle` (OPEN-6 of `ornis`) | #348 |
| 12 | The seals place outside the computer, with RFC 3161 time stamps of two services, verified (OPEN-10; closes AUD-7.5 and layer 3 of decision 0111) | #348 |
| 13 | A record of every change of issuers and of `max_scopes` read at start (OPEN-14) | #348 |
| 14 | Delivery under C6 1.0: release sheet, file names, image, `commands` (start, probe, version, configuration check, `verify_backup` through the audit chain), JSON Lines logs, exit codes, the stop signal on Windows. Released in 0.5.0 only if `ornis` publishes C6 1.0 and its check in time; otherwise it moves to 0.6.0 (RDM-5.1) | #348 |
| 15 | Implementation issues: audit (`behavior/audit/`), local storage, steps 11 to 14, F-09, F-11, F-12, F-17 and the checks of steps 4 to 7 | — |
| 16 | Lighter engineering review before 0.5.0 (RDM-3.3), in `spec/reviews/0.5.0.md` | — |

Requests of `ornis` (#348) outside 0.5.0: the aliases of persons after a change of identity
provider (OPEN-3) are planned in 0.12.0, with the move to object storage, because `ornis` needs
them in its 0.5.0. Browser protections (OPEN-9) do not apply: Accipiter serves no page. The split
of scopes (`ornis` sets only `max_scopes`) is confirmed. Signed Windows programs (OPEN-12) are
announced for C6 2.0 and not yet planned. #322 is closed in favor of #348: the bundled identity
provider belongs to `ornis` and is one more issuer for Accipiter (IDN-2.2).

### The platform board (`eribertocz/ornis#28`), read on 2026-12-19

| Row (DEP) | Light | Who waits | Needs from Accipiter | Needed by | Promised |
|---|---|---|---|---|---|
| 7 | Yellow | `ornis` 0.3.0 | 0.5.0: delivery under C6 1.0, local directory storage | 2027-02-12 (estimate) | 0.5.0 on 2026-12-25 |
| 9 | No date | Ceyx 0.5.0 | 0.7.0: discover (moved before the cache, decision 0115) | — | 0.7.0, no date |
| 10 | No date | `ornis` 0.5.0 | 0.12.0: move to object storage; aliases | — | 0.12.0, no date |

Row 7 is yellow because the promised date has no margin. Action: the implementation issues
that `ornis` 0.3.0 needs (local directory storage, the trust bundle, the seals outside the
computer, the delivery under C6) go first in the order of step 15, so that they are merged before
the freeze of 2026-12-25. Accipiter needs from `ornis` only row 2: `ornis` 0.1.0, now promised
for 2026-12-23.

## Waiting for the maintainer

- The target date of 0.5.0 (RDM-8.2) and the placing of the requests of `ornis` (#348): merging step 1 approves both.

## Blocked

- Nothing.
