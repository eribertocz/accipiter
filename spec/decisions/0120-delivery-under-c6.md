# 0120 — Accipiter 0.6.0 is delivered under the contract C6 1.0

**Decided by:** Maintainer (priority and version), 2026-12-22; specification author (technical form, FLU-11.1). **Status:** accepted.

## Context

`ornis` installs only releases that meet its delivery contract C6 1.0. Accipiter announced the
contract for 0.5.0 and then, on #348, for 0.6.0, but opened no issue for it. No release up to
`v0.5.1` meets it, and `ornis` 0.3.0 (2026-12-30) needs one that does.

## Decision

- The delivery comes before any new work of 0.6.0. The files are those of CIN-4.8; the check of
  `ornis` runs in a dry run before the tag and on the signed files in the release (CIN-4.9).
- A sheet that is valid but untrue would only move the failure to the installation, so the
  functions it declares enter with it: ADM-10.
- Backup is `stopped_copy`: it needs no new format, and the copy is verified by the audit chain.
  The keys inside a copy are not trusted, as in AUD-8.4a.
- An installer generates random bytes, not PEM files, and writes an address and a port, a path or
  a secret file; ADM-10.5 to ADM-10.8 accept those forms and keep the earlier ones.
- `ornis` writes only the declared keys and asks that every other key have a default (#348,
  2026-12-22), so ADM-10.12 gives them. Two are choices of the company, proposed to the
  maintainer: time zone `UTC` and retention of five years. The log names both, and `ornis` is
  asked to make them bindings.
- The Mergus catalog could only be read from an object store, so an installation on one computer
  could not serve data: ADM-10.13 reads it from a local directory.
- A promise to `ornis` has an issue from the first day, and a delay is said before the tag
  (CIN-4.10).

## Rejected

- Only the files, with the functions in 0.7.0: the sheet would declare a probe and a backup check
  that do not exist.
- A patch 0.5.2: a patch adds no function (RDM-8.6).

## Rules

ADM-10, CIN-4.2, CIN-4.3, CIN-4.5, CIN-4.7 to CIN-4.10, RDM-2, RDM-5.
