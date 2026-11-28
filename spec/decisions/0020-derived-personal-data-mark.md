# 0020 — Personal-data mark derived from Mergus and Menura

**Decided by:** Specification author, approved by the maintainer; reviewed by the Menura specification author. **Date:** 2026-11-28. **Status:** accepted.

## Context

The audit log must not hold personal data in clear text, and the model of Menura has no personal-data mark.

## Options considered

- **Chosen:** A field or metric is personal if any column of its physical inputs is tagged as personal in the Mergus manifest.
- Discarded: A mark of its own in the model.

## Decision

A field or metric is personal if any column of its physical inputs is tagged as personal in the Mergus manifest.

## Consequences

Over-marking is accepted as the safe side; the marks are recomputed on a model or publication change.

## Rules affected

AUD-4.5 to AUD-4.10.
