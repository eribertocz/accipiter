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
- **DIS-5.3.** It returns 1 000 values at most **[Default]**, and states whether there are more. The client MAY narrow with a text the value must contain, expressed as a Menura filter. The client MAY also send a `filter`, a Menura filter expression over the same model (QRY-3), such as the other active filters of a dashboard; Accipiter passes it to Menura with the text narrowing joined by `AND`, and never reads or rewrites it (PRI-5). A filter Menura rejects answers Menura's own compile error.
- **DIS-5.4.** The values a user sees are those their access rules allow. Accipiter does nothing special for it: the request path guarantees it.

## DIS-6 Freshness

- **DIS-6.1.** It returns, for the pinned publication: its identifier, when it was published and, for each dataset visible to the user: `data_as_of`, its target `fresh`, the age computed with the clock of Accipiter, whether it meets the target, and the health status (`healthy`, `stale` or `degraded`) Mergus recorded when publishing (MG-REQ-0259).
- **DIS-6.2.** The information comes from the Mergus manifest. Accipiter MUST NOT compute freshness by querying the data.
- **DIS-6.3.** The response uses dataset names of the model, never physical names.
- **DIS-6.4.** A dataset over live tables is stated as "no version; freshness unknown".
- **DIS-6.5.** The tables that back a dataset come from the field `sources` of its entry in `dependencies` of Menura (contract 1.1.0, Menura 1.2.0): its own relation and that of its aggregate, if it has one. That function does not depend on the user: Accipiter uses it only internally, and answers only about the datasets `describe` returned for that user. The freshness of a dataset is that of its most delayed table. **[Verified: Menura specification author, accepted for Menura 1.2.0, 2026-11-28]**

## DIS-7 Capabilities

- **DIS-7.1.** It returns: version of Accipiter and of its contracts; version of Menura; active doors; functions available to the identity that asks, according to its scopes; limits of its lane; result formats; business time zone and whether the client can change it; maximum session duration. From 0.11.0, when the effective scopes of the identity include `accipiter:background`, it also returns the job limits of JOB-1.4 that apply to that identity and their current use: concurrent jobs, stored bytes, result expiry, and the total stored-bytes cap of the installation. Without that scope it returns no job limits.
- **DIS-7.2.** It contains no business data and nothing of the model. It requires a valid token and no specific scope.
- **DIS-7.3.** It does not reveal: configured issuers, other lanes, internal addresses, or versions of the data stores beyond the dialect.

## DIS-8 Explain and news

- **DIS-8.1.** **Explain** returns the explanation of Menura for a request (`explain`). It requires `accipiter:audit` or `accipiter:operate`, and produces an `audit_read` record. It does not exist for the end user or in the MCP door, until Menura defines an explanation fit for them.
- **DIS-8.2.** **News of the model.** It compares the catalog of the user in the previous active model with their catalog in the current one, and returns the elements added, removed and changed.
- **DIS-8.3.** The comparison is made between two `describe` documents obtained with the **same security context**. By construction, it cannot show an element the user does not see in one of the two versions.
- **DIS-8.4.** A removed element may be due to it no longer existing or to the user no longer having access. The response MUST NOT distinguish the two cases.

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
| 9 | Capabilities with and without `accipiter:background` | With it, the job limits and their use; without it, no `jobs` member | DIS-7.1 |
