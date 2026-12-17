# 0110 — Ontology questions: direction, owners and start conditions

**Decided by:** Maintainer (scope, FLU-11.3), on the recommendation of the specification author, confirmed with conditions by the analysis of the Menura specification author. **Date:** 2026-12-17. **Status:** accepted as a direction; no version and no date.

## Context

The maintainer wants the product to answer questions over a map of business concepts and their
relationships (an ontology), not only over datasets and metrics. Menura lists the ontology layer
of Apache Ossie on its roadmap as investigated only. That layer is an unreleased draft which
changed incompatibly several times in three months and leaves open, among others, its
expression language, its query interface and its security.

Options considered: a separate repository with its own engine and store; the engine inside the
natural-language module; the engine inside Menura and Accipiter.

## Decision

- The ontology is thin, virtual, deterministic and read-only: a map over the semantic model,
  never a second copy of the data, and no actions or writes.
- **Menura** owns loading, validating and describing the map, and lowers an ontology question
  to an ordinary Menura query. **Accipiter** executes that query as any other: identity,
  ceilings, sessions, cache, limits, audit and receipt apply unchanged, and no ontology access
  rule exists; visibility derives from fields and datasets. The map of each company is content
  beside its semantic model. No new repository.
- Accipiter adds only what the doors and the records need: the routes or tools that accept an
  ontology question and return its description, and the identification of the map in the audit
  record and the receipt. These rules are written when the work starts, not before (ENG-6.2).
- Work starts in Accipiter when all three hold: Menura has released its ontology functions
  (in Menura they are opt-in and experimental at first); the Apache Ossie ontology layer has an
  official release or release candidate; the maintainer declares the minimum work of the
  applications that use Accipiter done.

## Consequences

RDM-7 gains a row without a version. Nothing changes before 1.0.0: RDM-6 does not offer
ontology questions, and no rule, contract or code is added now. A separate repository is
reconsidered only if actions or writes are ever approved.
