# 0040 — What the configuration of 0.1.0 checks and reports

**Decided by:** Specification author (technical decision, FLU-11.1). **Date:** 2026-11-28. **Status:** accepted.

## Context

0.1.0 delivers configuration validation and `accipiter check`. Writing its issue showed four gaps:

- the specification did not say how a command is given its files;
- it did not say what type each key has;
- it did not say what `check` prints or which status it exits with;
- the coverage put ADM-2.4 (`--connect`) and ADM-2.8 (start-up) in 0.1.0, but both check
  services that exist only from 0.3.0.

An implementer would have had to invent all of these.

## Options considered

- **Chosen:**
  - The configuration blocks of `reference/configuration.md` are the schema: the keys, the TOML
    type of each value, and which keys take a `secret:` reference. Constraints on values are added
    by the version that implements the rule that states them.
  - Files are given with a repeatable `--config`.
  - `check` prints a fixed, line-based report and never a value.
  - `--connect` becomes ADM-2.4a, and ADM-2.4a and ADM-2.8 move to 0.3.0.
  - Commands not offered yet answer `ACC_NOT_YET_AVAILABLE` with their version, which brings
    RDM-4.1 into 0.1.0.
- Discarded: A separate typed table of every key, in each file. It is more precise, but it
  duplicates 169 keys that the examples already show without conflict.
- Discarded: Reporting with an `accipiter.error` document. It needs a `request_id`, so a local
  command would need real randomness in 0.1.0, and its message is fixed per code, so it cannot name
  the file and the key (ADM-2.3).

## Decision

ADM-2.4 is reworded and ADM-2.4a, ADM-2.9, ADM-2.10, ADM-2.11 and ADM-2.12 are added, as chosen.

Coverage:
- 0.1.0 gains ADM-2.9 to ADM-2.12 and RDM-4.1, and loses ADM-2.8;
- 0.2.0 loses RDM-4.1;
- 0.3.0 gains ADM-2.4a and ADM-2.8.

## Consequences

0.1.0 has 19 rules, 0.2.0 97, 0.3.0 205; the total is 1020. A change to an example block of a
configuration file now changes the schema, so it is reviewed as a contract change.

## Rules affected

ADM-2.2, ADM-2.3, ADM-2.4, ADM-2.4a, ADM-2.8 to ADM-2.12, RDM-4.1, RDM-4.3.
