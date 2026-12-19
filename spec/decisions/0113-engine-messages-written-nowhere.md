# 0113 — The original message of the engine is written nowhere

**Decided by:** Specification author (technical decision, FLU-11.1). **Date:** 2026-12-19. **Status:** accepted.

## Context

Finding F-06 of the audit of 2026-12-14 (#266): ERR-1.6 and EXD-6.6 sent the original message of
the engine to the restricted technical log, on standard error. Engine conversion errors quote the
row values they failed on, and standard error usually reaches a log collector. That contradicts
PRI-12 and `AGENTS.md`: a result value is never written to logs.

Options considered:

1. Strip quoted literals and numbers from the message. A heuristic: a value written without quotes
   still passes, and every engine and version formats messages its own way.
2. Write the restricted log to a file only the service owner reads. The values would still be
   stored in a log, against PRI-12.
3. Write no engine message at all; give the operator the type of the engine error, which the
   engine takes from a fixed list.

## Decision

Option 3 (ERR-1.6, EXD-6.6). The executor derives the type of the error from the text before the
first `: ` of the message, accepted only when it has the shape of a type name (ASCII letters and
spaces, ending in ` Error`, at most 40 characters), else `unknown`. The detail of the restricted
log is composed by Accipiter only from fixed texts and identifiers.

## Consequences

The operator learns the kind of failure (conversion, out of range, binder, input and output) and
the request it belongs to, not the value. To see the exact failure, the query is repeated under
the rules of `admin/repeat.md`. A test plants a value in an engine error on a running server and
scans every output for it.
