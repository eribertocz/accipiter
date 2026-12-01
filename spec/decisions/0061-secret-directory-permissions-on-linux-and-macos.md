# 0061 — Permissions of the secret directory on Linux and macOS

**Decided by:** Specification author (technical decision, FLU-11.1). **Date:** 2026-12-01. **Status:** accepted.

## Context

The implementation of #94 found that OPS-4.1 did not say which mode bits make the secret directory
"readable by other system users", nor what the check does with symbolic links and subdirectories
(#95).

## Decisions

| Gap | Decision | Rules |
|---|---|---|
| Mode bits on Linux and macOS | Any permission bit for the group or for others (`mode & 0o077` not zero) on the directory or on an entry refuses the start, as for an SSH private key | OPS-4.1 |
| Symbolic links | Checked on their target, which is what a read goes through | OPS-4.1 |
| Subdirectories | Checked on their own mode; their content is not read | OPS-4.1 |

The Windows check (#95) is decided separately.

## Consequences

A deployment that mounts secret files with group or world permissions does not start until it
restricts them.
