# 0137 — A fixed message for an element the model marks unusable

**Decided by:** Specification author (technical decision, FLU-11.1), 2026-12-29. **Status:** accepted.

## Context

REC-6.4 delivers the diagnostics of Menura unchanged and never tells "not authorized" from "does not
exist". For `E0H-01` both cannot hold: its message explains the cause to whoever repairs the model,
with elements that the question does not name (#579).

## Decision

Accipiter delivers the code and the location of `E0H-01`, and a fixed message of its own (REC-6.4a).
Whoever repairs
the model has the cause in the load warnings that Menura gives when it loads it. PRI-5 stays whole: neither the
question, the SQL nor its parameters change.

## Alternatives rejected

- **Waiting for another message from Menura.** The adoption of a version would depend on another
  project. If Menura changes it, REC-6.4a is withdrawn.
- **Accepting the message as it is.** What a user may see is the description of the model
  (Menura SCY-4a.1).

## Consequences

- REC-6.4a and case 33 of `behavior/request-path.md`; MCP-5.4 names the exception.
