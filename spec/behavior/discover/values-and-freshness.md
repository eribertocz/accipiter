# Discover: values, freshness, capabilities, explain and news

## Purpose

The discover functions that are not the catalog or the search: the values of a field, how fresh
the data is, what this Accipiter can do, the explanation of a request, and what changed in the
model.

## Depends on

[`catalog.md`](catalog.md) (DIS-1), [`../request-path.md`](../request-path.md), [`../session/publications.md`](../session/publications.md).

## DIS-5 Values of a field

- **DIS-5.1.** "Values of a field" is a normal query: a request to Menura with that field as the only dimension, ordered, with a limit. It follows the complete request path: identity, limits, row permissions, cache and receipt. **[Verified: Menura specification author, a request with only dimensions is valid (QRY-3.1) and returns one row per distinct combination (E3-5.3) with security applied the same, 2026-11-28]**
- **DIS-5.2.** It requires `accipiter:query` in addition to `accipiter:discover`, because it returns business data.
- **DIS-5.3.** It returns 1 000 values at most **[Default]**, and states whether there may be more. The client MAY narrow with a text the value must contain, expressed as a Menura filter. The client MAY also send a `filter`, a Menura filter expression over the same model (QRY-3), such as the other active filters of a dashboard; Accipiter passes it to Menura with the text narrowing joined by `AND`, and never reads or rewrites it (PRI-5). A filter Menura rejects answers Menura's own compile error.
- **DIS-5.3a.** **Request and answer.** `POST /v1/values` takes `{"field", "contains", "filter", "limit"}`; only `field` is required, and `limit` goes from 1 to `values_max`, its value when absent. Accipiter asks Menura for the wide-table form with that field as its only dimension, ordered by it ascending, that limit, and the narrowings as filters (QRY-4.4 of Menura). The field is written to Menura, here and in the filter, as a dataset and a field in delimited identifiers, each in double quotes with its double quotes doubled, taken from the entry of the catalog and never by cutting the reference at a dot: without quotes Menura ignores the case of a name and could read another field. It answers an `accipiter.result` document, always in `json`, with its receipt and the member `may_have_more`: `true` when the number of rows equals the limit. A field that is not in the catalog of the user answers `ACC_DIS_NOT_FOUND`, before Menura compiles.
- **DIS-5.3b.** **Narrowing by text.** `contains`, 1 to 200 characters, is accepted for a field of logical type `text` only; another type answers `ACC_DIS_REQUEST_INVALID` on `/contains`. The filter is `CONTAINS(LOWER(<field>), LOWER('<text>'))` (E0F-10.2 of Menura), with every quote of the text doubled, the only character with a meaning in a text literal, so that no text changes the shape of the filter; `%` and `_` are ordinary characters. It ignores case, not accents: the comparison runs in the data store, and Menura 1.6.2 has no function that removes them. The search by value, which compares in Accipiter, ignores both (DIS-9.4b). Menura turns that literal into a bound parameter of the plan, as every literal of a request; Accipiter writes nothing into the SQL (REC-1.3).
- **DIS-5.4.** The values a user sees are those their access rules allow. Accipiter does nothing special for it: the request path guarantees it.

## DIS-6 Freshness

- **DIS-6.1.** It returns, for the pinned publication: its identifier, when it was published and, for each dataset visible to the user: `data_as_of`, its target `fresh`, the age computed with the clock of Accipiter, whether it meets the target, and the health status (`healthy`, `stale` or `degraded`) Mergus recorded when publishing (MG-REQ-0259).
- **DIS-6.1a.** **Answer.** `GET /v1/freshness` answers `{"publication", "datasets"}`. `publication` is `{"manifest_id", "published_at"}`; without an adopted publication it is `null` and `datasets` is empty. Each dataset, in the order of the catalog, is `{"dataset", "data_as_of", "target_seconds", "age_seconds", "meets_target", "status"}`. `age_seconds` is the clock of Accipiter minus `data_as_of`, in whole seconds, never negative. `target_seconds` is `null` when the model of Mergus declares none, and then `meets_target` is `null`; otherwise it is whether the age is at most the target.
- **DIS-6.1b.** **Several tables.** For a dataset with several tables (DIS-6.5), `data_as_of` is the oldest, `target_seconds` the smallest of those declared, and `status` the worst, from `healthy` to `stale` to `degraded`. If one of them has no `data_as_of`, then `data_as_of`, `age_seconds` and `meets_target` are `null`. If one of them is live or is not in the publication, the dataset answers as DIS-6.4 says.
- **DIS-6.2.** The information comes from the Mergus manifest. Accipiter MUST NOT compute freshness by querying the data.
- **DIS-6.3.** The response uses dataset names of the model, never physical names.
- **DIS-6.4.** A dataset with a live table is stated as "no version; freshness unknown": `status` is `unknown` and every other member but `dataset` is `null`.
- **DIS-6.5.** The tables that back a dataset come from the field `sources` of its entry in `dependencies` of Menura (contract 1.1.0, Menura 1.2.0, DEP-3.5): its own relation, those of its summaries, and those its row visibility reads. All of them decide what the user receives, so the freshness of a dataset is that of its most delayed table, also when that table belongs to a dataset the user does not see: the answer never names it nor says that it is the cause. That function does not depend on the user: Accipiter uses it only internally, and answers only about the datasets `describe` returned for that user.

## DIS-7 Capabilities

- **DIS-7.1.** It returns: version of Accipiter and of its contracts; version of Menura; active doors; functions available to the identity that asks, according to its scopes; limits of its lane; result formats; business time zone and whether the client can change it; maximum session duration. From 0.11.0, when the effective scopes of the identity include `accipiter:background`, it also returns the job limits of JOB-1.4 that apply to that identity and their current use: concurrent jobs, stored bytes, result expiry, and the total stored-bytes cap of the installation. Without that scope, or in an installation without `[jobs]` (JOB-1.6), it returns no job limits. When the limits are due and their use cannot be read from the work place, it answers `ACC_OPS_STORAGE_UNAVAILABLE` (decision 0142).
- **DIS-7.1a.** **Its values.** `functions` lists the operation identifiers of the API description that this version serves and the scopes of the identity allow, sorted, those that need no scope included. `limits` holds the limits in force for that identity with the names of `[limits.defaults]`; from 0.9.0 it also holds `daily_quota_seconds`, `null` without a quota, and the member `usage` holds the consumption (LIM-11.1). `lane` is that of its issuer (IDN-2) and, from 0.9.0, the one LIM-2.2 gives to this request. `doors` lists the doors that are turned on. The other members of `limits` are the five limits that a request or its user can reach: `timeout_seconds`, `max_rows`, `max_result_bytes`, `requests_per_minute` and `concurrent_requests`, each an integer, a size in bytes; those of the worker processes are of the installation and are not told. `contracts` holds only those that a function of this version answers or reads: `accipiter.job` is not there until 0.11.0.
- **DIS-7.2.** It contains no business data and nothing of the model. It requires a valid token and no specific scope.
- **DIS-7.3.** It does not reveal: configured issuers, other lanes, internal addresses, or versions of the data stores beyond the dialect.

## DIS-8 Explain and news

- **DIS-8.1.** **Explain** returns the explanation of Menura for a request (`explain`). It requires `accipiter:audit` or `accipiter:operate`, and produces an `audit_read` record, with the request in its sealed part only. The document names access rules, datasets joined to apply them and physical columns, which no other discover function gives (DIS-1.2, REC-6.5). It does not exist for the end user or in the MCP door, until Menura defines an explanation fit for them.
- **DIS-8.1a.** **Request and answer.** `POST /v1/explain` takes an `accipiter.request`, checked as a query is (REC-2.3), and answers the explanation document of Menura without change, with `Content-Type: application/json`. It is compiled with the security context of the identity that asks, never of another person. Nothing is executed. An error of compilation is answered as for a query.
- **DIS-8.2.** **News of the model.** It compares the catalog of the user in the previous active model with their catalog in the current one, and returns the elements added, removed and changed.
- **DIS-8.3.** The comparison is made between two `describe` documents obtained with the **same security context**. By construction, it cannot show an element the user does not see in one of the two versions. Both models are loaded with the catalog schema of the adopted publication, so that a difference is one of the model, not of the data.
- **DIS-8.3a.** **Answer.** `GET /v1/catalog/changes` answers `{"model", "previous_model", "changes"}`. It compares the active model with the one active immediately before it, whatever session the request carries. The ticket is not read, so none refuses the request. Each change is `{"kind", "reference", "change", "previous_reference"}`: `kind` is `dataset`, `field` or `metric`; `change` is `added`, `removed`, `changed` or `renamed`; `previous_reference` comes only in `renamed`, for an element with the same `id` and another reference (DIS-2.7). An element is `changed` when its member of the `describe` document differs, `ai_context.source` and `sql_metrics` apart. The same reference with another `id` is another element: one `removed` and one `added`. Order: datasets, fields, metrics; by reference in each; and at equal reference `removed`, `renamed`, `added`, `changed`. A dataset is not `changed` because one of its fields is.
- **DIS-8.3b.** **Without a previous model.** When no model was active before, or the previous one is withdrawn or cannot be read by this version or with this security context, `previous_model` is `null` and `changes` is empty.
- **DIS-8.4.** A removed element may be due to it no longer existing or to the user no longer having access. The response MUST NOT distinguish the two cases. It names the element, which that user could see while the previous model was active: whoever restricts an element because its name is a secret activates the corrected model and then one more version, and the name leaves the news.

## Test cases

| # | Case | Expected result | Rule |
|---|---|---|---|
| 1 | Values of "zone" for a user limited to one zone | Only that zone | DIS-5.4 |
| 2 | Values of a field with 5 000 values | 1 000, with the "there are more" indicator | DIS-5.3 |
| 3 | Values of a field without `accipiter:query` | 403 | DIS-5.2 |
| 4 | Freshness | Only names of the model, never physical ones | DIS-6.3 |
| 5 | Capabilities with a token without scopes | Answers; contains nothing of the model | DIS-7.2 |
| 6 | Explain through the MCP door | Does not exist | DIS-8.1 |
| 7 | News, for a user who lost access to a metric | The metric appears as removed, with no reason | DIS-8.4 |
| 8 | News, when a metric the user cannot see was added | Does not appear | DIS-8.3 |
| 10 | Values with `contains = "50%_o'x"` | Only values with exactly that text, in any case; no wildcard acts | DIS-5.3b |
| 16 | Values with `contains = "potosi"` over "POTOSI" and "Potosí" | Only "POTOSI" | DIS-5.3b |
| 11 | Values with `limit = 3` over a field with 3 values | 3 rows, `may_have_more = true` | DIS-5.3a |
| 12 | Freshness of a dataset with two tables, of 1 and 5 hours, targets 2 and 6 hours | Age of 5 hours, target of 2, `meets_target = false` | DIS-6.1b |
| 13 | News, with an element renamed with the same `id` | One `renamed`, with its previous reference | DIS-8.3a |
| 14 | News with only one model ever activated | `previous_model = null`, no changes | DIS-8.3b |
| 15 | Explain a request that does not compile | The error of Menura, as in a query; an `audit_read` record | DIS-8.1a |
| 9 | Capabilities with and without `accipiter:background` | Before 0.11.0, no `jobs` member in either. From 0.11.0, with it, the job limits and their use | DIS-7.1 |
| 17 | Values of `"segment"` in a model that also has `SEGMENT` in the same dataset, and of a field named `Seg Ment` | The values of the field asked for, in both | DIS-5.3a |
| 18 | Freshness without an adopted publication | `publication = null`, no datasets | DIS-6.1a |
| 19 | Freshness of a dataset with one versioned table and one live, and of one whose table is not in the publication | `unknown`, the rest `null`, in both | DIS-6.1b, DIS-6.4 |
| 20 | Freshness of a dataset whose row rule reads a table loaded three days ago | Three days; the table and its dataset are not named | DIS-6.5 |
| 21 | Explain of a request with a personal value in a filter | The value is only in the sealed part of the `audit_read` record | DIS-8.1 |
| 22 | News after an element keeps its reference and changes its `id` | One `removed` and one `added` | DIS-8.3a |
