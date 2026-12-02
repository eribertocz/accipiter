# 0066 — The place of `accipiter-windows-acl` in ENG-2

**Decided by:** Specification author (technical decision, FLU-11.1). **Date:** 2026-12-02. **Status:** accepted.

## Context

Decision 0064 creates the crate `accipiter-windows-acl`, the only one allowed to use `unsafe`,
to read the access control list of a path on Windows. The diagram of ENG-2 and the crate table did
not name it, so the `dependency-graph` check would refuse its edge.

## Decision

| Rule | Change |
|---|---|
| ENG-2 diagram and table | `windows-acl ← storage`, on Windows targets only; the crate's single responsibility |
| ENG-2.4 | It is not a component: it depends on no crate of the workspace, and only `accipiter-storage` depends on it |

## Consequences

The implementation issue of the Windows check adds the edge to the `dependency-graph` check.
