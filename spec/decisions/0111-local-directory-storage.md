# 0111 — Storage places on a local directory

**Decided by:** Maintainer (scope, FLU-11.3), on the recommendation of the specification author. **Date:** 2026-12-19. **Status:** accepted; planned for 0.5.0 and 0.12.0.

## Context

Every storage place of Accipiter is S3-compatible object storage (OPS-2, decision 0063). A single
person who runs the whole platform on one computer has no such store, so the platform cannot be
installed there. The other modules already accept a local directory. The platform must serve a
single person and grow to a company without reinstalling.

Options considered: a local-directory backend in Accipiter; an object store shipped with the
platform and maintained by it. The second adds a third-party server to install, update and watch
on every small installation.

## Decision

- **0.5.0.** Each storage place (durable, seals, work) MAY be a local directory instead of an
  object storage bucket. A local directory serves exactly one replica; Accipiter refuses to start
  a second replica on the same directory. The same rules of OPS-2 apply where a file system can
  meet them (conditional writes, expiry, encryption by Accipiter, separate places).
- On a local directory the seals cannot be locked against change and deletion by their owner.
  Accipiter declares this weaker tamper protection in its status and its documentation; it never
  presents a local directory as equivalent to locked object storage.
- **0.12.0.** A supported move of every place from a local directory to object storage, with the
  audit chain and its seals intact, without reinstalling.
- The detailed rules are written when 0.5.0 is planned (ENG-6.2).

## Consequences

The 0.5.0 and 0.12.0 rows of RDM-2 name this work. OPS-2 keeps object storage as the store of
every multi-replica installation.
