# Discover: catalog

## Purpose

How a client learns what it may ask: the catalog of each user, how it is versioned and paged,
what an element shows, what can be combined, and the governance data and languages of the model.

## Depends on

[`search.md`](search.md), [`values-and-freshness.md`](values-and-freshness.md), [`../errors.md`](../errors.md) (ERR-1.7), [`../cache.md`](../cache.md) (CCH-8), [`../request-path.md`](../request-path.md) (REC-6.7), [`../../doors/mcp.md`](../../doors/mcp.md) (MCP-5.1).

The rule prefix is DIS; `DSC` is not used because Menura uses it for its model description contract.

**[Verified: Menura "model description" contract, 2026-11-28]**

| Fact | Menura rule |
|---|---|
| `describe(model, security context)` returns only what that user can use: datasets with their fields (reference, label, description, type, whether it is a time field, grains, `ai_context`), metrics (reference, description, type, class and reachable datasets) and ambiguous paths | DSC-2 |
| An unauthorized object is absent; it never appears marked as restricted | DSC-3.1 |
| It contains no data values, attribute values or conditions of access rules | DSC-3.3 |
| The document is deterministic and carries `model_hash` and `security_fingerprint` | DSC-2, DSC-3.4 |
| It does not need the catalog state | DSC-3.5 |

## DIS-1 Principles

- **DIS-1.1.** Everything Accipiter says about the model comes from `describe` of Menura, called with the security context of the request. Accipiter MUST NOT keep a catalog of its own or read the model another way to answer a user.
- **DIS-1.2.** No discover function MUST reveal the existence of an object `describe` did not return for that user. This includes: results, correction suggestions, counts, error messages and the order of the results.
- **DIS-1.3.** Requesting an unauthorized object and requesting a nonexistent one MUST give the same response (ERR-1.7).
- **DIS-1.4.** Accipiter adds no artificial intelligence and no natural-language interpretation. Search is by text.
- **DIS-1.5.** Accipiter only transmits what the model declares. It MUST NOT invent descriptions, units, synonyms or examples.
- **DIS-1.6.** Every discover function requires `accipiter:discover`, except those that state another scope.
- **DIS-1.7.** Discover functions are recorded in the audit log as requests, with their kind. Those that execute a query (DIS-5, DIS-9) follow the complete request path.

## DIS-2 The catalog

- **DIS-2.1.** The catalog of a user is the `describe` document of Menura for the pinned model and their security context, presented in the contract `accipiter.catalog` (`contracts/catalog.md`).
- **DIS-2.2.** Each catalog has a `catalog_version`: a hash of `model_hash` and `security_fingerprint`. Two requests with the same `catalog_version` receive the same catalog.
- **DIS-2.3.** **Did anything change?** The client MAY send the `catalog_version` it already has. If it matches, Accipiter answers "no changes", with no content.
- **DIS-2.4.** **In parts.** The catalog can be requested complete, or in parts: the list of datasets and metrics without detail; one dataset with its fields; one metric. Lists are delivered in pages, with a cursor.
- **DIS-2.5.** Accipiter MAY keep the catalog in memory by `catalog_version` (CCH-8). An entry is not used for another `catalog_version`.
- **DIS-2.6.** With a session ticket, the catalog is that of the model pinned by the session. Without a ticket, that of the active model.
- **DIS-2.7.** Each element is identified by the reference Menura gives. If the model declares an `id` for the element (Menura extension since its 1.4.0), the catalog delivers it next to the reference, and "news of the model" shows a rename as `renamed`. Without an `id`, a rename appears as one removed and one added (Menura DEP-4.2). Accipiter creates no identifiers of its own and does not try to guess renames. **[Verified: Menura specification author, accepted for Menura 1.3.0, 2026-11-28]**

## DIS-3 Seeing an element and what can be combined

- **DIS-3.1.** **Seeing an element** returns everything `describe` contains about a dataset, a field or a metric.
- **DIS-3.2.** **What can be combined.** For one metric, it returns the reachable datasets and their visible fields. For a set of metrics, the intersection. It comes from `describe` (reachable datasets), with no computation of its own over the model.
- **DIS-3.3.** If there is an ambiguous path between two datasets, the response states it with the two witness paths Menura gives, so that the client asks the user to choose.
- **DIS-3.4.** "What can be combined" is a help, not a guarantee: the final validity of a request is decided by Menura when compiling. "Check and estimate" exists to confirm it (REC-6.7).

## DIS-10 Governance data and languages

- **DIS-10.1.** Since Menura 1.4.0, `describe` delivers, if the model declares them, the business metadata of the `business` extension: unit, synonyms, owner, certification (status and date) and translations of label and description per language. Accipiter transmits them in the catalog, includes synonyms and translations in the search, and does not interpret them. If the model does not declare them, they do not exist: Accipiter does not invent them. **[Verified: Menura specification author, accepted for Menura 1.3.0, 2026-11-28]**
- **DIS-10.1a.** `ai_context` arrives from Menura wrapped with the mark `trust: "untrusted_model_content"`. Accipiter transmits it with that wrapper, without opening or interpreting it (MCP-5.1).
- **DIS-10.2.** The language is requested with the standard header of the protocol (`Accept-Language` in the API), with BCP 47 tags. If the element does not have that language, the original text of the model is delivered, and the response states which language was used.

## Fields, configuration and codes

| Function | Scope | Executes a query |
|---|---|---|
| Catalog, seeing an element, what can be combined, search, news | `accipiter:discover` | No |
| Freshness | `accipiter:discover` | No |
| Capabilities | Valid token | No |
| Values of a field, search by value | `accipiter:discover` and `accipiter:query` | Yes |
| Explain | `accipiter:audit` or `accipiter:operate` | No |

| Code | Rule | Class |
|---|---|---|
| `ACC_DIS_NOT_FOUND` | DIS-1.3 | `not_found` |
| `ACC_DIS_CURSOR_INVALID` | DIS-2.4 | `invalid_request` |

## Test cases

| # | Case | Expected result | Rule |
|---|---|---|---|
| 1 | The catalog of a user with no access to a dataset | The dataset does not appear | DIS-1.2 |
| 2 | A search for the exact name of an unauthorized metric | Zero results, no suggestion | DIS-1.2 |
| 3 | A search with a typo close to an unauthorized name | No "did you mean" toward that name | DIS-1.2 |
| 4 | Seeing an unauthorized element and a nonexistent one | Identical responses | DIS-1.3 |
| 5 | Two users with the same permissions | Same `catalog_version` and same catalog | DIS-2.2 |
| 6 | The client sends its current `catalog_version` | "No changes", no content | DIS-2.3 |
| 7 | Another model is activated | A different `catalog_version` | DIS-2.2 |
| 8 | The catalog inside a session after another model is activated | That of the pinned model | DIS-2.6 |
| 9 | A catalog of a thousand metrics | Delivered in pages | DIS-2.4 |
| 10 | What can be combined with a metric | Matches the reachable datasets of Menura | DIS-3.2 |
| 11 | Two datasets with an ambiguous path | The response carries the two paths | DIS-3.3 |
| 12 | A metric without an `id` is renamed between two versions of the model | News shows it as one removed and one added | DIS-2.7 |
