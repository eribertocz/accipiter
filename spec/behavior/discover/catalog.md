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
| It does not need the catalog state; loading the model before it does need the catalog schema of a publication | DSC-3.5, E0H-2.2 |

## DIS-1 Principles

- **DIS-1.1.** Everything Accipiter says about the model comes from `describe` of Menura, called with the security context of the request. Accipiter MUST NOT keep a catalog of its own or read the model another way to answer a user.
- **DIS-1.2.** No discover function MUST reveal the existence of an object `describe` did not return for that user. This includes: results, correction suggestions, counts, positions, error messages and the order of the results. The one exception is explain (DIS-8.1), whose readers are administrators.
- **DIS-1.3.** Requesting an unauthorized object and requesting a nonexistent one MUST give the same response (ERR-1.7).
- **DIS-1.3a.** **Nor by the time it takes.** Every reference a user sends is looked up only in the catalog of that user (DIS-2.1). An unauthorized reference and a nonexistent one therefore take the same steps, in the same order, with the same record; no step, log line or metric finds out which of the two it was, and none reads the whole model to answer.
- **DIS-1.4.** Accipiter adds no artificial intelligence and no natural-language interpretation. Search is by text.
- **DIS-1.5.** Accipiter only transmits what the model declares. It MUST NOT invent descriptions, units, synonyms or examples. The mark of DIS-1.5a is the one fact it calculates.
- **DIS-1.5a.** **Personal data (from 0.10.0).** Each field and each metric of the catalog carries `personal`, `true` or `false`, wherever `accipiter.catalog` describes it: the same mark that masks a filter in the audit log (AUD-4.5 to AUD-4.9), calculated with the publication the request uses. One that cannot be determined is `true`. With `view = list`, a metric carries no `personal`, as it carries none of its other details. The mark is not a permission: it hides nothing, and says to whoever receives the data, such as an assistant, that it must be treated as personal.
- **DIS-1.6.** Every discover function requires `accipiter:discover`, except those that state another scope.
- **DIS-1.7.** Discover functions are recorded in the audit log as requests, with their kind. Those that execute a query (DIS-5, DIS-9) follow the complete request path.
- **DIS-1.7a.** **Their records.** A function that executes no query has one `request` record, an end record, with `purpose = "discover"`, the `operationId` in `asked.action`, the pinned model in `pinned`, and its body, if it has one, in the sealed part (AUD-3.2); it has no start record, because no business data leaves. The clear-text part never holds a searched text. The record is confirmed by the store before the answer is sent; if it cannot be written, the answer is `ACC_AUD_UNAVAILABLE`. An answer 304 is recorded the same way. Explain has instead the `audit_read` record of DIS-8.1. A query of DIS-5 or DIS-9 has the start and end records and the receipt of a query, with `purpose = "discover"` and the `operationId` in `asked.action`. Search by value has both: the record of the function itself, with the searched text in its sealed part, and those of each list it reads. A request rejected before its work has the one record of AUD-2.2, explain included.
- **DIS-1.8.** **Limits and failures.** Every discover function passes the stages of identity and limits of a query: it counts in the requests per minute and in the simultaneous requests (LIM-4.2, LIM-4.3). Without an active model it answers `ACC_REC_NO_ACTIVE_MODEL`, except "capabilities". Loading a model needs the catalog schema of a publication, so without an adopted publication every function answers `ACC_REC_NO_DATA_PUBLICATION`, except "capabilities" and freshness (DIS-6.1a). A context that Menura does not admit answers the code a query gets.
- **DIS-1.9.** **Keys of 0.7.0.** `[discover]` becomes available in 0.7.0, and every key of it is optional. Out of these ranges a value is `value not allowed`: `search_max_chars` 1 to 1000, `search_page_size` 1 to 500, `values_max` 1 to 10000, `value_search_max_distinct` 1 to 100000, `value_search_max_matches` 1 to 100. `value_search_fields` is a list of different references, written exactly as the catalog writes the reference of a field (DIS-3.1a), empty when absent; DIS-9.2a says which stop the start.

## DIS-2 The catalog

- **DIS-2.1.** The catalog of a user is the `describe` document of Menura for the pinned model and their security context, presented in the contract `accipiter.catalog` (`contracts/catalog.md`).
- **DIS-2.2.** Each catalog has a `catalog_version`: a hash of `model_hash`, `security_fingerprint` and the language used (DIS-10.2a). Two requests with the same `catalog_version` receive the same catalog.
- **DIS-2.2a.** **Its form.** `catalog_version` is `acc-cat1:` and the SHA-256, in lower-case hexadecimal, of the canonical JSON (RFC 8785) of the array `[model_hash, security_fingerprint, language, contract_version, compiler_version]`, where `contract_version` is that of `accipiter.catalog` and `compiler_version` that of Menura: two replicas with different releases never share a version. From 0.10.0 the array has one more member at its end: the references of the elements of that catalog marked `personal` (DIS-1.5a), in the order of the catalog, so that a change of the labels in Mergus changes the version. `model_hash` depends on the column types of the publication, so a publication that changes one changes the version.
- **DIS-2.3.** **Did anything change?** The client MAY send the `catalog_version` it already has. If it matches, Accipiter answers "no changes", with no content.
- **DIS-2.4.** **In parts.** The catalog can be requested complete, or in parts: the list of datasets and metrics without detail; one dataset with its fields; one metric. Lists are delivered in pages, with a cursor.
- **DIS-2.4a.** **Request and answer of the catalog.** `GET /v1/catalog` takes the query parameters `view` (`full`, the default, or `list`), `limit` (1 to 500, 100 when absent **[Default]**) and `cursor`. It answers an `accipiter.catalog` document. Its elements are the datasets, then the metrics, each in the order of Menura (DSC-3.4), and a page holds at most `limit` of them; a dataset counts as one element with all its fields. `datasets` and `metrics` are always present, empty when the page holds none. With `view = list`, a dataset or metric has only `reference`, `id`, `label` and, for a metric, `kind`. It also carries the mark of DIS-10.2a when its `label` has no translation in the language used. The ambiguous paths are not in the catalog, because their number can grow with the square of the datasets: "what can be combined" gives them (DIS-3.3). `next_cursor` is absent in the last page. An invalid `view` or `limit` answers `ACC_DIS_REQUEST_INVALID`.
- **DIS-2.4b.** **Cursors.** A cursor is an opaque text valid only for the function, the parameters and the `catalog_version` that produced it; with any other, or damaged, it answers `ACC_DIS_CURSOR_INVALID` and the client starts again from the first page. A page therefore never mixes two catalogs. A cursor is not secret nor signed: whatever it holds, it only chooses a place in the catalog of the user who sends it, and never makes the server read or compute more than the first page does.
- **DIS-2.5.** Accipiter MAY keep the catalog in memory by `catalog_version` (CCH-8). An entry is not used for another `catalog_version`. To find it without calling `describe`, the key is the loaded model and every role and attribute of the admitted security context, never a part of them such as the roles alone, and from 0.10.0 also the personal columns of the publication (AUD-4.5), because its marks depend on them (DIS-1.5a). At most 64 catalogs are kept **[Default]**, and the least recently used leaves first.
- **DIS-2.5a.** **Loaded models.** A replica keeps the models it has loaded, at most 4 **[Default]**, by model version and SHA-256 of the catalog schema document they were loaded with. Queries and discover functions share them, and simultaneous requests for one that is missing load it once. A model is never loaded for each request.
- **DIS-2.6.** With a session ticket, the catalog is that of the model pinned by the session. Without a ticket, that of the active model.
- **DIS-2.7.** Each element is identified by the reference Menura gives. If the model declares an `id` for the element (Menura extension since its 1.5.0), the catalog delivers it next to the reference, and "news of the model" shows a rename as `renamed`. Without an `id`, a rename appears as one removed and one added (Menura DEP-4.2). Accipiter creates no identifiers of its own and does not try to guess renames. **[Verified: Menura specification author, accepted for Menura 1.3.0, 2026-11-28]**

## DIS-3 Seeing an element and what can be combined

- **DIS-3.1.** **Seeing an element** returns everything `accipiter.catalog` holds about a dataset, a field or a metric.
- **DIS-3.1a.** **Request and answer.** `POST /v1/catalog/element` takes `{"kind", "reference"}`: `kind` is `dataset`, `field` or `metric`, and `reference` is compared byte for byte with the references of the catalog of the user. It answers `{"catalog_version", "model", "language", "kind", "element"}`, with the element as `accipiter.catalog` writes it. A reference that is not in that catalog answers `ACC_DIS_NOT_FOUND`, whose message never says whether it exists for others (DIS-1.3).
- **DIS-3.1b.** **Bodies.** The body of every `POST` of this folder is a JSON object; it may carry `session` (API-2.3). An unknown field, a missing one or a value of another type answers `ACC_DIS_REQUEST_INVALID` with `location`, a JSON Pointer (ERR-2.2), before the model is read. For a query parameter, `location` is `/` and its name. A ticket sent twice, or in the header and in the body, answers `ACC_REC_REQUEST_MALFORMED` as in a query (API-2.3a), and a body over the maximum `ACC_REC_REQUEST_TOO_LARGE`.
- **DIS-3.1c.** **Order of the checks.** After identity, scope and limits, the first check that fails answers: (1) the body is a JSON object, with its fields and types, in the order in which the rule of the function lists them; (2) ranges and lengths, in the same order; (3) the session, or the active model; (4) the publication; (5) the cursor; (6) the references, in the order in which they come. `If-None-Match` is compared last, so a request that is not valid never answers 304.
- **DIS-3.2.** **What can be combined.** For one metric, it returns the reachable datasets and their visible fields. For a set of metrics, the intersection. It comes from `describe` (reachable datasets), with no computation of its own over the model.
- **DIS-3.2a.** **Request and answer.** `POST /v1/catalog/combinable` takes `{"metrics": [...]}`, 1 to 50 different metric references. It answers `{"catalog_version", "model", "language", "datasets", "ambiguous_paths", "more_ambiguous_paths"}`: the datasets every one of those metrics reaches, with their fields, in the order of the catalog, possibly none; the ambiguous paths whose two ends are among them, at most 100 in the order of Menura **[Default]**; and whether there are more. One reference that is not a metric of the catalog of the user answers `ACC_DIS_NOT_FOUND` for the whole request, with its `location`.
- **DIS-3.3.** If there is an ambiguous path between two datasets, the response states it with the two witness paths Menura gives, so that the client asks the user to choose.
- **DIS-3.4.** "What can be combined" is a help, not a guarantee: the final validity of a request is decided by Menura when compiling. "Check and estimate" exists to confirm it (REC-6.7).

## DIS-10 Governance data and languages

- **DIS-10.1.** Since Menura 1.5.0, `describe` delivers, if the model declares them, the business metadata of the `business` extension: unit, owner, certification (status, date and authority) and translations of label, description and synonyms per language (BIZ-2 of Menura); the synonyms of the original language come in `ai_context` (BIZ-1.2 of Menura). Accipiter transmits them in the catalog, includes synonyms and translations in the search, and does not interpret them. If the model does not declare them, they do not exist: Accipiter does not invent them. **[Verified: Menura specification author, accepted for Menura 1.3.0, 2026-11-28]**
- **DIS-10.1a.** `ai_context` arrives from Menura wrapped with the mark `trust: "untrusted_model_content"` and its `source`. Accipiter delivers `{"value", "trust"}`, both unchanged, and never `source`: its pointer holds the position of the element in the whole model, which tells how many hidden elements come before it (DIS-1.2). Accipiter does not interpret `value`; only the search reads it, as text (DIS-4.1).
- **DIS-10.2.** The language is requested with the standard header of the protocol (`Accept-Language` in the API), with BCP 47 tags. If the element does not have that language, the original text of the model is delivered, and the response states which language was used.
- **DIS-10.2a.** **Which language.** The language used is the first tag that the ranges of `Accept-Language`, in order of preference, find by the lookup of RFC 4647 (section 3.4) among the translation tags present in the catalog of the user; `und` when there is none, no header or an invalid one: the model does not declare the language of its original text. An element with a translation in that language carries its `display_name` as `label` and its `description`; a text without a translation stays in the original, and that element carries `"language": "und"`. References, `business` and `ai_context` never change.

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
| `ACC_DIS_REQUEST_INVALID` | DIS-3.1b | `invalid_request` |

## Test cases

| # | Case | Expected result | Rule |
|---|---|---|---|
| 1 | The catalog of a user with no access to a dataset | The dataset does not appear | DIS-1.2 |
| 2 | A search for the exact name of an unauthorized metric | Zero results, no suggestion | DIS-1.2 |
| 3 | A search with a typo close to an unauthorized name | No "did you mean" toward that name | DIS-1.2 |
| 4 | Seeing an unauthorized element and a nonexistent one | Identical responses | DIS-1.3 |
| 25 | An unauthorized reference and a nonexistent one, in element, combinable and values | The same bodies apart from `request_id`, the same record apart from the sealed part, the same calls to the interfaces | DIS-1.3a |
| 5 | Two users with the same permissions | Same `catalog_version` and same catalog | DIS-2.2 |
| 6 | The client sends its current `catalog_version` | "No changes", no content | DIS-2.3 |
| 7 | Another model is activated | A different `catalog_version` | DIS-2.2 |
| 8 | The catalog inside a session after another model is activated | That of the pinned model | DIS-2.6 |
| 9 | A catalog of a thousand metrics | Delivered in pages | DIS-2.4 |
| 10 | What can be combined with a metric | Matches the reachable datasets of Menura | DIS-3.2 |
| 11 | What can be combined, over two datasets with an ambiguous path | The response carries the two paths | DIS-3.3 |
| 26 | An element with `ai_context`, before and after a hidden field is added in front of it | The same element, byte for byte; no `source` | DIS-10.1a |
| 27 | The catalog and a search with an active model and no adopted publication | `ACC_REC_NO_DATA_PUBLICATION` | DIS-1.8 |
| 28 | Two users with the same roles and one different attribute, one after the other, that see different fields | Each their own catalog | DIS-2.5 |
| 29 | 64 simultaneous requests after a model is activated | The model is loaded once | DIS-2.5a |
| 30 | A search with a text too long and a damaged cursor | `ACC_DIS_SEARCH_TOO_LONG` | DIS-3.1c |
| 31 | A request with a matching `If-None-Match` and `limit=0` | `ACC_DIS_REQUEST_INVALID` on `/limit` | DIS-3.1c |
| 12 | A metric without an `id` is renamed between two versions of the model | News shows it as one removed and one added | DIS-2.7 |
| 20 | Two requests of the catalog, the second answered 304 | Two end records with `purpose = "discover"` and `asked.action = "getCatalog"`; no start record | DIS-1.7a |
| 21 | The audit log refuses the write while a user asks for the catalog | `ACC_AUD_UNAVAILABLE`; no catalog is sent | DIS-1.7a |
| 22 | The request over the limit per minute is one of the catalog | `ACC_LIM_RATE` | DIS-1.8 |
| 23 | The catalog, and capabilities, without an active model | `ACC_REC_NO_ACTIVE_MODEL`; capabilities answers | DIS-1.8 |
| 24 | `values_max = 0` | `discover.values_max: value not allowed` | DIS-1.9 |
| 13 | The same catalog asked with `limit = 2` over two datasets and three metrics | Pages of 2, 2 and 1; the three pages together equal the catalog asked whole | DIS-2.4a |
| 14 | A cursor used after another model is activated, without a session | `ACC_DIS_CURSOR_INVALID` | DIS-2.4b |
| 15 | See an element with `kind = "table"` | `ACC_DIS_REQUEST_INVALID` on `/kind` | DIS-3.1b |
| 16 | Two metrics that reach `{A, B}` and `{B, C}` | Only `B`, with its fields | DIS-3.2a |
| 17 | `Accept-Language: de-CH, fr;q=0.5` over a catalog with translations `de` and `fr` | `language` = `de`; an element translated only to `fr` keeps its original text and says `und` | DIS-10.2a |
| 18 | The same catalog in `de` and without a header | Different `catalog_version` | DIS-2.2a |
| 19 | `view = list` | No fields nor descriptions | DIS-2.4a |
