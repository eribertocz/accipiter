# Session: adopting publications and models

## Purpose

How Accipiter learns that Mergus published new data, what it checks before using it, and what
happens when a publication or a model is withdrawn.

## Depends on

[`tickets.md`](tickets.md), [`../cache.md`](../cache.md) (CCH-6), [`../admin/models.md`](../admin/models.md).

## SES-6 Adopting publications and models

- **SES-6.1.** Accipiter learns the current publication by reading the pointer of the environment that Mergus publishes (`catalog/envs/<environment>/latest`). It reads it every 30 seconds **[Default]**, because Mergus offers no remote notification.
- **SES-6.2.** A new publication is not used until it is **adopted**. Adopting requires, in this order: reading the complete manifest; validating it against its contract; building the catalog state for Menura; and validating the active model against that state. **In 0.3.0**, which has no periodic read (SES-6.1 arrives in 0.4.0), Accipiter reads the pointer of `mergus.environment` from `mergus.catalog_url` once, at start-up, and adopts that publication. Without an active model, the last step is skipped and the model is validated when it is activated (ADM-3.4). If the pointer cannot be read or adoption fails, Accipiter still starts, records an alarm with the reason (SES-6.4), and data requests receive `ACC_REC_NO_DATA_PUBLICATION` until a restart adopts one.
- **SES-6.3.** The validation of the model against the catalog state uses the strict mode of Menura: any invalid state is a failure, not a warning. **[Verified: Menura specification author, strict mode accepted for Menura 1.2.0, 2026-11-28]**
- **SES-6.4.** If adoption fails, Accipiter keeps offering the previous publication, records an alarm with the reason and retries at the next read of the pointer. It MUST NOT serve a publication that was not adopted.
- **SES-6.5.** Adoption is atomic: a request sees the complete previous publication or the complete new one.
- **SES-6.6.** Mergus never deletes manifests or catalog documents (MG-REQ-0257): Accipiter reads them again from the Mergus catalog when it needs them and keeps no copy of its own. It does keep the list of the publications it adopted and when.
- **SES-6.7.** Accipiter keeps every model version that was active for as long as a ticket that pins it may exist.
- **SES-6.8.** **Withdrawn publication.** Mergus marks a publication as withdrawn by writing `envs/<environment>/withdrawn/<manifest_id>.json` **before** moving the pointer (MG-REQ-0256). At every read of the pointer (SES-6.1), Accipiter reads the new markers first and the pointer afterwards. A publication with a marker is treated as withdrawn: its results are purged from the cache (CCH-6) and every request with a ticket that pins it fails with `ACC_SES_PUBLICATION_WITHDRAWN`. A publication with a marker is never adopted. **[Verified: Mergus decision 0055, MG-REQ-0256, phase 0.7 of Mergus, 2026-11-28]**
- **SES-6.9.** **Withdrawn model.** If an administrator marks a model version as withdrawn, every request with a ticket that pins it fails with `ACC_SES_MODEL_WITHDRAWN`.

## Fields, configuration and codes

```toml
[mergus]
catalog_url = "s3://mergus-catalog"   # the place where Mergus publishes (SES-6.1)
credentials = "secret:mergus_catalog_read"   # read only
environment = "prod"                  # reads catalog/envs/<environment>/latest
```

`[mergus]` is reached through `[storage.s3]`, like Accipiter's own places (OPS-2.1). Accipiter
only reads it (SES-6.6), and it is not one of Accipiter's places: OPS-2.6 and OPS-2.7 do not apply
to it.

| Code | Rule | Class |
|---|---|---|
| `ACC_SES_PUBLICATION_WITHDRAWN` | SES-6.8 | `gone` |
| `ACC_SES_MODEL_WITHDRAWN` | SES-6.9 | `gone` |

## Test cases

| # | Case | Expected result | Rule |
|---|---|---|---|
| 1 | A new publication that breaks the active model | Not adopted; the previous one stays; alarm | SES-6.4 |
| 2 | A request during an adoption | Sees one complete publication, never a mix | SES-6.5 |
| 3 | A publication withdrawn by Mergus | `ACC_SES_PUBLICATION_WITHDRAWN`; cache purged | SES-6.8 |
