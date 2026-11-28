# 0018 — Rehearsal and repeat return no values

**Decided by:** Specification author, approved by the maintainer. **Date:** 2026-11-28. **Status:** accepted.

## Context

Administrators and auditors need to compare results, but are not necessarily authorized to see the business figures.

## Options considered

- **Chosen:** A rehearsal returns differences without values; a repeat returns a verdict, fingerprints and row counts, without rows.
- Discarded: Showing the values to the administrator or the auditor.

## Decision

A rehearsal returns differences without values; a repeat returns a verdict, fingerprints and row counts, without rows.

## Consequences

Whoever needs the figures runs the query with their own permissions.

## Rules affected

ADM-4.4, ADM-5.6.
