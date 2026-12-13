# 0103 — Reading DuckLake catalogs of the Mergus shared profile (SQLite) in 0.4.0

**Decided by:** Maintainer (scope, FLU-11.3), on the recommendation of the specification author. **Date:** 2026-12-13. **Status:** accepted.

## Context

0.4.0 read only DuckLake catalogs whose metadata catalog is a local DuckDB file (Mergus profile
`local`). A worker that holds such a catalog attached keeps Mergus from committing to it (finding
of pull request 226). The Mergus profile `local` serves one process only (MG-REQ-0521), and Mergus
requires a catalog that serves several clients when Mergus and the executor run at the same time
(MG-REQ-0524). So with 0.4.0 as it stood, Mergus could not publish while Accipiter read.

Mergus offers two catalogs that serve several clients:

- `shared`: a SQLite file on the same machine;
- `cloud`: PostgreSQL. It also works on the same machine when `data_path` names a local
  directory (MG-REQ-0521.2).

## Decision

- **0.4.0 reads `ducklake:sqlite:<file>`.** The file must be local and `data_path` absent or
  local (EXD-2.4). The worker attaches it read-only at the manifest's snapshot, exactly as in
  EXD-4.5.
- **Source of `sqlite`.** As for `ducklake` (decision 0096): the binary that the DuckDB project
  signs for the pinned DuckDB version and each platform, which it publishes as `sqlite_scanner`.
  It is pinned by SHA-256 per platform, embedded in the binary, and loaded with the signature
  check on. Accipiter compiles nothing and downloads nothing at run time.
- **PostgreSQL in 0.5.0.** It needs a password, which the manifest never carries (MG-REQ-0254.5).
  Accipiter would need its own design for keeping and using that credential, so PostgreSQL waits
  for a decision of its own.

## Alternatives rejected

- **Only the `local` profile in 0.4.0.** Mergus could not publish while Accipiter reads.
- **PostgreSQL first.** It needs a credential design, which is more work and more risk than 0.4.0
  can take.

## Consequences

- EXD-2.4 lists `sqlite`, and EXD-3.5a covers several extension files. Test cases 28 and 29 are
  new. Test case 26 now uses a PostgreSQL catalog as the unreadable form.
- EXD-2.4 stays **[To verify]**: the signed `sqlite` loading on the four platforms, and Mergus
  committing while a worker holds the catalog attached.
- The `sqlite` extension is MIT and contains SQLite (public domain).

## Rules affected

EXD-2.4, EXD-3.5a.
