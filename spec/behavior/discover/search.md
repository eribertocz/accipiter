# Discover: search and search by value

## Purpose

How a user finds a metric or a field by text, and how a user finds which field holds a given
value, without either ever revealing something the user cannot see.

## Depends on

[`catalog.md`](catalog.md) (DIS-2.1), [`values-and-freshness.md`](values-and-freshness.md) (DIS-5), [`../audit/personal-data.md`](../audit/personal-data.md) (AUD-4.5).

## DIS-4 Search

- **DIS-4.1.** The search covers only the catalog of the user (DIS-2.1): references, labels, descriptions, synonyms, translations and the texts inside `value` of `ai_context` (DIS-10.1), never the names of its members nor its wrapper.
- **DIS-4.2.** The search ignores case and accents, and tolerates typos. The algorithm is deterministic: the same catalog and the same text give the same results in the same order.
- **DIS-4.2a.** **Words.** A text is compared after Unicode normalization NFKD, without its combining marks, with each character in its full upper case and that in its full lower case (so `Straße` is `strasse`, and `σας` equals `ΣΑΣ`), and split into words at every character that is neither a letter nor a digit. A text without words answers `ACC_DIS_REQUEST_INVALID`. An element is a result when every word searched matches a word of its texts, in one of these classes, from best to worst: `0` equal; `1` the word of the element starts with it; `2` the word of the element contains it, from 3 characters; `3` a typo: an optimal string alignment distance of 1 for a searched word of 4 to 7 characters, or of at most 2 from 8 characters.
- **DIS-4.2b.** **Which text.** Each word also has the place where it matched: `0` reference or label, in any language; `1` synonym; `2` description; `3` any other text of `value` of `ai_context`. The match of a word is its best pair (class, place), the class first. The match of an element is the list of its pairs, worst first, compared in order; the smaller is the better.
- **DIS-4.3.** Order of the results: first by match; at equal match, by usage; at equal usage, by reference; at equal reference, by kind: dataset, field, metric.
- **DIS-4.4.** Usage is a general count of how often each metric and field was asked for, without identities. It only orders elements the user already sees.
- **DIS-4.4a.** **Which usage.** Each replica counts in memory, per UTC day, the requests with `purpose = "query"` that ended `ok` and asked for each metric or field (`asked.metrics` and `asked.dimensions`), for at most 20 000 names a day. When the day ends, and at an orderly stop, it writes them in the work place as `usage/<day>/<start of the replica>.json`, names and counts only. From one hour after midnight UTC, each replica adds up the 30 days before that midnight **[Default]**, in the background, and uses that table until the next day; it deletes the objects older than those. A dataset counts zero. A search never reads the store nor the audit log. Without a table every count is zero and the search still answers: usage only orders, so a count lost with a replica is accepted.
- **DIS-4.4b.** **One order for every page.** The cursor carries the SHA-256 of the table that ordered the first page. A replica that does not hold that table, today's or the one of the day before, answers `ACC_DIS_CURSOR_INVALID`.
- **DIS-4.5.** The search text has a maximum of 200 characters and of 10 different words **[Default]**; beyond either it answers `ACC_DIS_SEARCH_TOO_LONG`. The results are delivered in pages of 50 at most **[Default]**. The same two limits hold for the text of the search by value.
- **DIS-4.5a.** **Request and answer.** `POST /v1/catalog/search` takes `{"text", "limit", "cursor"}`; `limit` and `cursor` are optional, and `limit` goes from 1 to `search_page_size`, its value when absent. Datasets, fields and metrics are searched. It answers `{"catalog_version", "model", "language", "matches", "next_cursor"}`; each match is `{"kind", "reference", "id", "label", "description", "matched_in"}`, with `matched_in` one of `name`, `synonym`, `description` and `ai_context`, the place of its worst word. No count of results is given.
- **DIS-4.6.** The searched text, of this search and of the search by value, is written to the audit log in the sealed part only, because it may contain personal data.

## DIS-9 Search by value

- **DIS-9.1.** The administrator declares in the configuration which fields are searchable by value. No field is searchable by default.
- **DIS-9.1a.** At most 20 fields are declared; more is `value not allowed` on `discover.value_search_fields`, and so are as many fields as the requests per minute that one replica admits in the most limited lane (LIM-4.5). One search costs one request, as every discover function, and one more for each declared field in the catalog of the user, whether its list is read or not, so that the cost never tells that others exist nor what a replica remembers. Accipiter takes them all from the limit in one step; when not enough are left it answers `ACC_LIM_RATE`, takes none and reads no list.
- **DIS-9.2.** A field that is personal, or that cannot be determined (AUD-4.5 to AUD-4.9), is never searched by value.
- **DIS-9.2a.** **When it is checked.** At start and at each change of the active model or of the adopted publication, each declared field is checked against both, and a search checks it also against the model and the publication it is pinned to. A field that does not exist, is personal, or whose logical type in the catalog of the user is not `text` is **not searchable**: it is left out, with the alarm `value_search_field_excluded` that carries `ACC_DIS_VALUE_SEARCH_FIELD_EXCLUDED` and its reference, and returns when it is searchable again. It never stops the start nor the service: a change of the data or of the model must not leave the replicas unable to start. Only a text that cannot be the reference of a field in any model (it has no `.` with text on both sides, holds a control character, or has more than 257 characters), or that is written twice, stops the start, with `ACC_DIS_VALUE_SEARCH_FIELD_INVALID`: no model and no data can make it valid.
- **DIS-9.3.** A searchable field with more than 10 000 distinct values **[Default]** is excluded from the search by value, with the alarm `value_search_field_too_large` for the administrator (OPS-5.7). The null value is not counted and never matches. A replica remembers it for that model, publication and permissions fingerprint, and does not read the list again; at most 1 000 of these are remembered **[Default]**.
- **DIS-9.4.** The list of values of each searchable field is obtained with DIS-5, with the security context of the user who searches. Accipiter MUST NOT copy values to a separate index or share lists between different permission profiles. From 0.8.0, the result cache avoids repeating the query, with its Menura key.
- **DIS-9.4a.** **How it runs.** `POST /v1/values/search` takes `{"text"}`, with at least 2 letters or digits. Every searchable field that is in the catalog of the user is read, always all of them and in the order of the configuration, over the same model and publication, so that neither the cost nor the records depend on the text. Each list is a request of its own, with its `request_id`, its records and its receipt. It is internal: it asks for two values more than `value_search_max_distinct`, the null among them, and the limit of rows of the `json` format (REC-2.8) does not hold for it. A field with more values, or whose list exceeds the rows its plan or its lane allows, is excluded for this answer. If a list fails for any other cause, the whole function answers that error.
- **DIS-9.4b.** **Which values match.** A value matches when, compared as in DIS-4.2a, its text contains the searched text, spaces included. The matches come in the order of the fields and of their lists; the first `value_search_max_matches` are delivered and `may_have_more` says whether there were others.
- **DIS-9.5.** The response states, for each match: the field, the value and the dataset. 20 matches at most **[Default]**. It answers `{"matches", "may_have_more", "excluded_fields"}`: each match is `{"field", "dataset", "value", "request_id"}`, with the `request_id` of its list, whose receipt accredits the value; `excluded_fields` names only fields of the catalog of the user (DIS-1.2) that DIS-9.3 or DIS-9.4a left out of this search; one that DIS-9.2a leaves out is told only to the administrator, by its alarm.
- **DIS-9.6.** It requires `accipiter:query` in addition to `accipiter:discover`.

## Fields, configuration and codes

```toml
[discover]
search_max_chars = 200
search_page_size = 50
values_max = 1000
value_search_max_distinct = 10000
value_search_max_matches = 20
value_search_fields = ["GEOGRAPHY.DEPARTMENT", "GEOGRAPHY.ZONE"]   # as the catalog writes them
```

| Code | Rule | Class |
|---|---|---|
| `ACC_DIS_SEARCH_TOO_LONG` | DIS-4.5 | `invalid_request` |
| `ACC_DIS_VALUE_SEARCH_FIELD_INVALID` | DIS-9.2a | Does not start |
| `ACC_DIS_VALUE_SEARCH_FIELD_EXCLUDED` | DIS-9.2a | Alarm |
| `ACC_DIS_VALUE_SEARCH_FIELD_TOO_LARGE` | DIS-9.3 | Alarm |

## Test cases

| # | Case | Expected result | Rule |
|---|---|---|---|
| 1 | A search for "colection" | Finds "collection" | DIS-4.2 |
| 2 | The same search twice | Same order | DIS-4.2 |
| 3 | A personal field declared as searchable | Accipiter starts; the field is never read; alarm `value_search_field_excluded` | DIS-9.2, DIS-9.2a |
| 4 | A search for "Cochabamba" by value | Returns the field "department" | DIS-9.5 |
| 5 | A search by value for a value the user cannot see | Zero results | DIS-9.4 |
| 6 | A searchable field with 50 000 values | Excluded, with an alarm | DIS-9.3 |
| 15 | Search by value over 5 visible fields and one hidden, with 5 requests left in the minute, and then with 6 | First `ACC_LIM_RATE`, no list read and one record; then it answers | DIS-9.1a |
| 16 | "potosi" by value over "Potosí" | It matches | DIS-9.4b |
| 13 | A new publication marks as personal the column of a declared field | The field leaves the search at once; alarm `value_search_field_excluded`; serving continues | DIS-9.2a |
| 14 | A declared field of type `integer`, and one that does not exist | Both left out with the alarm | DIS-9.2a |
| 8 | "facturacion" over a metric labeled "Facturación" and one described "Facturación por zona" | Both; first the one of the label | DIS-4.2b, DIS-4.3 |
| 9 | "enrgy" (5 characters) and "nrg" over "energy" | The first finds it as a typo; the second does not | DIS-4.2a |
| 10 | Two equal matches, one with more requests in the last 30 days | First the more used; the second page keeps the order although a new day began | DIS-4.4a, DIS-4.4b |
| 11 | Search by value over two declared fields, one not visible to the user | The record of the search, with the text sealed, and the records of one list; the other field is not named | DIS-1.7a, DIS-9.4a, DIS-9.5 |
| 17 | Search by value for a user who sees none of the declared fields | No matches, and the record of the search | DIS-1.7a |
| 18 | A text of 11 different words | `ACC_DIS_SEARCH_TOO_LONG` | DIS-4.5 |
| 19 | "model" and "datasets" over elements whose `ai_context` does not say them | No result | DIS-4.1 |
| 20 | The second page asked to a replica with another table of usage | `ACC_DIS_CURSOR_INVALID` | DIS-4.4b |
| 21 | A session pinned to a publication where the column of a declared field is personal, and is not today | The field is not read | DIS-9.2a |
| 22 | A field with 10 000 values and a null, and one with 10 001 values | The first is searched; the second excluded | DIS-9.3, DIS-9.4a |
| 23 | `value_search_fields = ["GEOGRAPHY"]`, and a list with the same field twice | Accipiter does not start: `ACC_DIS_VALUE_SEARCH_FIELD_INVALID` | DIS-9.2a |
| 24 | "strasse", "ΣΑΣ", "facturacion" and "FI" over "Straße", "σας", "Facturación" and "ﬁ" | Each finds its own, class `0` | DIS-4.2a |
| 12 | A search of only `"--"` | `ACC_DIS_REQUEST_INVALID` on `/text` | DIS-4.2a |
| 7 | Search by value from two permission profiles | They do not share lists | DIS-9.4 |
