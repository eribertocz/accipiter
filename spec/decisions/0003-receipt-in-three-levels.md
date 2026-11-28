# 0003 — Receipt in three levels

**Decided by:** Maintainer. **Date:** 2026-11-26. **Status:** accepted.

## Context

A receipt that explains everything would reveal SQL, physical tables and access rules to whoever holds it.

## Options considered

- **Chosen:** Three levels: user, auditor and operator. The user level shows nothing of the compiled plan.
- Discarded: Showing lineage and access rules to the user.

## Decision

Three levels: user, auditor and operator. The user level shows nothing of the compiled plan.

## Consequences

The auditor and operator levels are regenerated on demand and each read is recorded.

## Rules affected

RCP-1.4, REC-6.5.
