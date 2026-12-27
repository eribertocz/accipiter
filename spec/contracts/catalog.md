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
| `language` | Yes | string | BCP 47 tag of the language used, `und` for the original text (DIS-10.2a) |
| `datasets` | Yes | array | Datasets of the page, possibly none |
| `metrics` | Yes | array | Metrics of the page, possibly none |
| `next_cursor` | No | string | Present when there are more elements (DIS-2.4) |

Dataset: `reference` (`name` in Menura), `id` (if the model declares it, DIS-2.7), `label`, `description`, `fields`,
`ai_context` (`value` and `trust`, DIS-10.1a) and `business` (if the model declares it, DIS-10.1).

Field: `reference`, `id`, `label`, `description`, `type` (the `logical_type` object of Menura), `is_time`, `grains` (`time_grains`), `ai_context`
and `business`.

Metric: `reference`, `id`, `label`, `description`, `type` (as in a field), `ai_context`, `kind` (`base`, `derived` or `context`, as Menura's
model description delivers it), `reachable_datasets` and `business`.

A field and a metric also carry `personal`, a boolean, from 0.10.0 (contract 1.1.0, DIS-1.5a). The schema does not require it, so a document of 1.0.0 stays valid; a reader that does
not find it treats the element as personal. When a version of
Menura gives them, a metric carries whether it adds and whether higher is better, with the names and
values of Menura, and lacks them when Menura does (#501).

`business`: the object of Menura without change (BIZ-2): `unit`, `owner`, `certification` and `translations`.

A dataset, field or metric carries `language` only when its text is not in the language of the
document (DIS-10.2a). Members without a value are absent, never `null`.

Two members of `describe` are not delivered: `ai_context.source` (DIS-10.1a), and `sql_metrics`, which
means something only in the SQL form that the SQL door brings (0.14.0).

Accipiter adds nothing else to what Menura declares (DIS-1.5). An element the user is not authorized
to see is absent (DIS-1.2).
