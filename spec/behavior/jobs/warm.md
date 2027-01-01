# Jobs: warm

## Purpose

How results are computed in advance, after each publication, so that dashboards answer from the
cache, without warming ever granting access to anything.

## Depends on

[`background.md`](background.md), [`../session/publications.md`](../session/publications.md) (SES-6.2), [`../cache.md`](../cache.md), [`../audit/records.md`](../audit/records.md) (AUD-2.1a), [`../admin/operations.md`](../admin/operations.md).

## JOB-8 Warm

- **JOB-8.1.** The warm plan is a list of entries; each has: a question, a permission profile (roles and attributes) and a time zone. It is administered by whoever has `accipiter:admin` (`admin/`), and every change is recorded.
- **JOB-8.1a.** **Its form.** `PUT /v1/admin/warm-plan` takes `{"entries": [{"name", "query" or "sql", "roles", "attributes", "time_zone"}, …]}`, at most 500 entries **[Default]**, each with a `name` of its own of 1 to 64 characters. `GET` answers `{"version", "replaced_at", "entries"}`, each entry with `last_run`: `{"manifest_id", "at", "status", "code"}` of the replica that answers, or `null`. `status` is `stored`, `already_stored`, `skipped` or `failed`. Without a plan, `version` is 0 and `entries` is empty. Each version is one object in the durable place, written only if absent, so that the earlier ones are kept; every replica knows the new one within a minute.
- **JOB-8.1b.** **When there is warming.** The lane `warm` starts its processes only with the table `[limits.lanes.warm]` and with `[cache]` turned on. Without either, the plan can be read and replaced, nothing runs, and each `last_run` stays `null`.
- **JOB-8.2.** After adopting each publication (SES-6.2), Accipiter executes the entries of the plan in the lane `warm`. So it does after a model is activated and after the plan is replaced, because both change what the cache lacks. They run in the order of the plan, one by free process of the lane. An entry whose result is already in the cache, in memory or shared, is not executed.
- **JOB-8.3.** Each entry goes through the normal request path with a security context built from its profile and a reserved subject (`system:warm`, of the reserved issuer `system`, a name that no issuer of the configuration may take). Its result is stored **only** in the result cache. It is delivered to nobody, and there is no way to collect it. It has no receipt that anybody can read.
- **JOB-8.4.** A user later receives that result only if their own request, compiled with their own permissions, obtains the same `cache_key.key`. Warming grants no access.
- **JOB-8.5.** An entry whose result is not cacheable (a live table) is skipped and reported to the administrator.
- **JOB-8.6.** If another publication is adopted while a warming runs, the pending entries of the previous one are abandoned.
- **JOB-8.7.** Each execution is recorded with the purpose `warm` (AUD-2.1a). A failure of one entry does not stop the others and is reported to the administrator.
- **JOB-8.8.** This works because the security fingerprint of Menura is computed only from the roles and attributes declared in the model; the subject and the actor are excluded (SEC-3.6, PLN-6.8). **[Verified: Menura specification author, 2026-11-28]**

## Test cases

| # | Case | Expected result | Rule |
|---|---|---|---|
| 1 | Warming, and then a user with that profile | Cache hit, with its own receipt | JOB-8.4 |
| 2 | Warming, and then a user with another profile | Does not receive that result | JOB-8.4 |
| 3 | A search for a way to collect a warming result | None exists | JOB-8.3 |
| 4 | A new publication during the warming | What is pending from the previous one is abandoned | JOB-8.6 |
| 5 | The same publication adopted by two replicas with a shared tier | The second finds the entries stored | JOB-8.2 |
| 6 | A plan replaced, with `[cache]` off | It is kept; nothing runs | JOB-8.1b |
| 7 | An issuer of the configuration called `system` | `value not allowed` | JOB-8.3 |
