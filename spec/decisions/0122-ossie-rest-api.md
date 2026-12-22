# 0122 — Accipiter serves the Apache Ossie REST API, after 1.0.0

**Decided by:** Maintainer (scope, FLU-11.3), 2026-12-22, on the recommendation of the specification author. **Status:** accepted as a direction; no version and no date.

## Context

Menura asked who should own the Apache Ossie REST API (menura#863). Read at commit `ac32edbe` of
`apache/ossie`, `rest/openapi.yaml` is version 0.1.0, declared beta: `GET /config`, the registry
`/v1/models` and `POST /v1/validate`, with no query. It needs network, storage, identity and
access control. Menura is a pure function; Mergus publishes data; `ornis` installs. Accipiter
already registers, validates, versions, activates and records models (ADM-3).

## Decision

- **Owners.** The repository of each company is where a model is written. Menura says whether it
  is valid. Accipiter keeps it, controls who sees it and serves it. No new program.
- **Stage 1, reading and validating:** starts when Accipiter 1.0.0 is released and Ossie has an
  official release that includes the API.
- **Stage 2, creating, replacing and deleting:** starts when stage 1 works and a real client
  needs it. How the many named models of Ossie relate to the single active model is designed then.
- **Conditions of both stages:**
  1. Reading a whole model needs a scope of its own kind, never only `accipiter:query`: a model
     names every metric and table, and nobody may find out what they are not allowed to see.
  2. Writing never activates. A replacement registers a new version (ADM-3.2, ADM-3.4).
  3. Deleting withdraws; the copy is kept as ADM-3.9 says.
  4. It is off by default.
  5. Every read, validation and change is recorded in the audit log.
- The rules are written when the work starts, not before (ENG-6.2).

## Consequences

RDM-7 gains a row. Nothing changes before 1.0.0. The draft has the single feature `models` for
reading and writing, so a server that only reads cannot declare it: Menura is asked to raise it.

## Rejected

- Menura as the server: it would need network and storage, against its principle P2.
- A separate program: a second store of models, identity and audit that could disagree.
- Building it now: the draft may still change in incompatible ways.

## Rules

RDM-7.
