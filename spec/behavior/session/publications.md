# Session: adopting publications and models

## Purpose

How Accipiter learns that Mergus published new data, what it checks before using it, and what
happens when a publication or a model is withdrawn.

## Depends on

[`tickets.md`](tickets.md), [`../cache.md`](../cache.md) (CCH-6), [`../admin/models.md`](../admin/models.md).

## SES-6 Adopting publications and models

- **SES-6.1.** Accipiter learns the current publication by reading the pointer of the environment that Mergus publishes (`catalog/envs/<environment>/latest`). It reads it every 30 seconds **[Default]**, because Mergus offers no remote notification.
- **SES-6.2.** A new publication is not used until it is **adopted**. Adopting requires, in this order: reading the complete manifest; validating it against its contract; building the catalog state for Menura; and validating the active model against that state. **In 0.3.0**, which has no periodic read (SES-6.1 arrives in 0.4.0), Accipiter reads the pointer of `mergus.environment` from `mergus.catalog_url` once, at start-up, and adopts that publication. Without an active model, the last step is skipped and the model is validated when it is activated (ADM-3.4). If the pointer cannot be read or adoption fails, Accipiter still starts, records an alarm with the reason (SES-6.4), and data requests receive `ACC_REC_NO_DATA_PUBLICATION` until a restart adopts one. In 0.3.0 Accipiter MUST NOT serve a publication that was not adopted, every failed adoption raises the alarm `publication_rejected`, and nothing is written under `adoptions/` (the list of SES-6.6 arrives in 0.4.0).
- **SES-6.3.** The validation of the model against the catalog state uses the strict mode of Menura: any invalid state is a failure, not a warning. **[Verified: Menura specification author, strict mode accepted for Menura 1.2.0, 2026-11-28]**
- **SES-6.4.** If adoption fails, Accipiter keeps offering the previous publication, records an alarm with the reason and retries at the next read of the pointer. It MUST NOT serve a publication that was not adopted. Each failed adoption raises exactly one alarm: `model_incompatible` when only the last step of SES-6.2 fails (the publication is valid and the active model is not valid against its catalog state), and `publication_rejected` when any earlier step fails or the entry of SES-6.6 cannot be written. The `system` audit record of the failure is `publication_rejected` in both cases (AUD-3.5).
- **SES-6.5.** Adoption is atomic: a request sees the complete previous publication or the complete new one.
- **SES-6.6.** Mergus never deletes manifests or catalog documents (MG-REQ-0257): Accipiter reads them again from the Mergus catalog when it needs them and keeps no copy of its own. It does keep the list of the publications it adopted and when. The list lives in the durable place (OPS-2), shared by every replica and kept across restarts, as one object per adopted publication: `adoptions/<environment>/<manifest_id>.json`, where `<environment>` is `mergus.environment`. Its content is the RFC 8785 canonical JSON of `{"adopted_at": <instant>, "environment": <environment>, "manifest_id": <manifest_id>, "published_at": <published_at of the manifest>}`, with `adopted_at` in RFC 3339, UTC, with microseconds, read from the injected clock when the steps of SES-6.2 end. After those steps, and before serving the publication, the replica writes the object only if absent (OPS-2.3). If the store rejects the write because the object exists, the replica keeps the stored object unchanged: `adopted_at` is that of the first replica that adopted the publication, and the adoption succeeds. If the object can be neither written nor read, the adoption fails (SES-6.4). An object that exists but whose content is not the canonical JSON of an entry with the expected `environment` and `manifest_id` is corrupt: it is never rewritten or skipped. An adoption that meets it fails (SES-6.4), and a lookup that meets it, by `manifest_id` or while listing by instant, fails with `ACC_OPS_STORAGE_UNAVAILABLE`, as when the durable place cannot be read, so that an answer never depends on which objects happened to be readable. An object is never rewritten or deleted, so a publication the pointer names again keeps its first `adopted_at`. A lookup by `manifest_id` reads that object; a lookup by instant (SES-4.1) lists the objects of `adoptions/<environment>/` at the moment of the lookup. A replica MAY keep in memory the objects it has read, because they never change.
- **SES-6.7.** Accipiter keeps every model version that was active for as long as a ticket that pins it may exist.
- **SES-6.8.** **Withdrawn publication.** Mergus marks a publication as withdrawn by writing `envs/<environment>/withdrawn/<manifest_id>.json` **before** moving the pointer (MG-REQ-0256). At every read of the pointer (SES-6.1), Accipiter reads the pointer first and the new markers afterwards, and only then adopts: a pointer that has already moved past a withdrawn publication is always read with its marker. A publication with a marker is treated as withdrawn: its results are purged from the cache (CCH-6) and every request with a ticket that pins it fails with `ACC_SES_PUBLICATION_WITHDRAWN`, except to renew the session, which pins the publication offered, and to close it. Opening a session in the past over it (SES-4) gives the same error. A publication with a marker is never adopted: if the pointer names one, the publication offered stays. If the one offered gets a marker, it stops being offered, and until the pointer names one without a marker a request without a ticket answers `ACC_REC_NO_DATA_PUBLICATION`. The alarm `publication_withdrawn` is raised while the publication that the pointer names, or the one that was offered, has a marker, and ends when another is adopted. The markers are the last complete set (CCH-6.3a): when they cannot be listed, nothing new is adopted in that read, which counts as a failed adoption (SES-6.4). A pointer that names a publication with a marker is not a failed adoption: it raises only `publication_withdrawn`. **[Verified: Mergus decision 0055, MG-REQ-0256, phase 0.7 of Mergus, 2026-11-28]**
- **SES-6.9.** **Withdrawn model.** If an administrator marks a model version as withdrawn, every request with a ticket that pins it fails with `ACC_SES_MODEL_WITHDRAWN`.

## Fields, configuration and codes

```toml
[mergus]
catalog_url = "s3://mergus-catalog"   # the place where Mergus publishes (SES-6.1); from 0.6.0 also a local directory (ADM-10.13)
# location = "/var/lib/mergus/gold"   # in place of catalog_url, from 0.8.0: the `[gold]` location of Mergus (ADM-10.14)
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
| 1 | A new publication that breaks the active model | Not adopted; the previous one stays; alarm `model_incompatible` | SES-6.4 |
| 2 | A request during an adoption | Sees one complete publication, never a mix | SES-6.5 |
| 3 | A publication withdrawn by Mergus | `ACC_SES_PUBLICATION_WITHDRAWN`; cache purged | SES-6.8 |
| 4 | Two replicas adopt the same publication, then both restart | One object under `adoptions/`, with the `adopted_at` of the first; both find it after the restart | SES-6.6 |
