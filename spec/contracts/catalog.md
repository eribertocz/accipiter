# Contract: `accipiter.catalog`

## Purpose

The catalog of a user: what `describe` of Menura returns for the pinned model and that user's
security context, with its version and its paging.

## Depends on

[`README.md`](README.md) (CON-1), [`../behavior/discover/catalog.md`](../behavior/discover/catalog.md) (DIS-2, DIS-3, DIS-10).

## Fields, configuration and codes

| Field | Required | Type | Detail |
|---|---|---|---|
| `contract`, `contract_version` | Yes | string | `accipiter.catalog` |
| `catalog_version` | Yes | string | DIS-2.2 |
| `model` | Yes | string | Identifier of the model version |
| `language` | Yes | string | BCP 47 tag of the language used (DIS-10.2) |
| `datasets` | No | array | Datasets visible to the user |
| `metrics` | No | array | Metrics visible to the user |
| `ambiguous_paths` | No | array | As Menura delivers them (DIS-3.3) |
| `next_cursor` | No | string | Present when there are more elements (DIS-2.4) |

Dataset: `reference`, `id` (if the model declares it, DIS-2.7), `label`, `description`, `fields`,
and `business` (if the model declares it, DIS-10.1).

Field: `reference`, `id`, `label`, `description`, `type`, `is_time`, `grains`, `ai_context`
(wrapped as Menura delivers it, DIS-10.1a) and `business`.

Metric: `reference`, `id`, `description`, `type`, `kind` (`base`, `derived` or `context`, as Menura's
model description delivers it), `reachable_datasets` and `business`.

`business`: `unit`, `synonyms`, `owner`, `certification` (`status`, `date`).

Accipiter adds no field to what Menura declares (DIS-1.5). An element the user is not authorized
to see is absent (DIS-1.2).
