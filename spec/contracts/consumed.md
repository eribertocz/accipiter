# Contracts Accipiter consumes

## Purpose

The contracts of other modules Accipiter reads, which it never changes (CON-1.3). The exact
versions each release supports are in its compatibility matrix (CIN-5).

## Depends on

[`README.md`](README.md) (CON-1), [`../roadmap.md`](../roadmap.md) (RDM-5), [`../engineering/testing.md`](../engineering/testing.md) (TST-3.4, TST-3.5).

## Fields, configuration and codes

From Menura (crate `menura-core`, 1.2.0 onward):

| Contract | Menura rules | Used in |
|---|---|---|
| Query (`menura.query`) | QRY | `behavior/request-path.md` (REC-2.2, REC-6.1) |
| Security context | SEC | `behavior/identity/scopes-and-claims.md` (IDN-7) |
| Compiled plan | PLN | `behavior/request-path.md` (REC-6 to REC-8), `behavior/cache.md` |
| Model description (`describe`) | DSC | `behavior/discover/` |
| Model dependencies (`dependencies`, contract 1.1.0) | DEP | `behavior/audit/personal-data.md` (AUD-4.5), `behavior/discover/values-and-freshness.md` (DIS-6.5) |
| Model comparison (`diff`) | DEP | `behavior/admin/models.md` (ADM-4.3) |
| Catalog state | CAT | `behavior/session/publications.md` (SES-6.2) |
| Executor contract (version 1.2.0) | EXE, REXE | `executors/` |

From Mergus:

| Document | Mergus rules | Used in |
|---|---|---|
| Manifest (`schemas/mergus_manifest/v1/schema.json`) | MG-REQ-0253 to MG-REQ-0259 | `behavior/session/publications.md`, `executors/duckdb.md` (EXD-4) |
| Environment pointer (`catalog/envs/<environment>/latest`) | — | `behavior/session/publications.md` (SES-6.1) |
| Withdrawn marker (`envs/<environment>/withdrawn/<manifest_id>.json`) | MG-REQ-0256 | `behavior/session/publications.md` (SES-6.8) |
| Personal-data tags per column, in the manifest | MG-REQ-1037 | `behavior/audit/personal-data.md` (AUD-4.5) |

Accipiter writes no examples of these documents: its tests use those the owning module
publishes (TST-3.5, CFS-2.2).
