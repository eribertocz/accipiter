# 0064 — The Windows check of the secret directory

**Decided by:** Maintainer, on the recommendation of the specification author (FLU-11.3). **Date:** 2026-12-02. **Status:** accepted.

## Context

OPS-4.1 and TEC-1.7 require that Accipiter does not start when the secret directory is readable
by other users, on every platform of TEC-1.5. On Windows this means reading the access control
list, which the standard library does not expose; the only way is the Win32 API through
`windows-sys`, and every call is `unsafe`, which ENG-3.1 forbade (#95). Calling `icacls` depends on
a localized text output; leaving Windows unchecked drops a security check.

## Decision

Option A of #95:

| Rule | Change |
|---|---|
| ENG-3.1 | One exception: the crate `accipiter-windows-acl`, which only reads the access control list of a path. `#![deny(unsafe_code)]`, one allowing module, a `// SAFETY:` comment per block |
| TEC-2 table | `windows-sys` 0.61, Microsoft, Windows targets only |
| OPS-4.1 | What "readable by other users" means on Windows |
| AGENTS.md | Names the exception |

## Consequences

The `unsafe` check of CI learns the exception. `accipiter-storage` keeps `#![forbid(unsafe_code)]`
and calls the new crate only on Windows.
