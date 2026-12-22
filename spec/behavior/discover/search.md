# Discover: search and search by value

## Purpose

How a user finds a metric or a field by text, and how a user finds which field holds a given
value, without either ever revealing something the user cannot see.

## Depends on

[`catalog.md`](catalog.md) (DIS-2.1), [`values-and-freshness.md`](values-and-freshness.md) (DIS-5), [`../audit/reading-and-expiry.md`](../audit/reading-and-expiry.md) (AUD-8.5), [`../audit/personal-data.md`](../audit/personal-data.md) (AUD-4.5).

## DIS-4 Search

- **DIS-4.1.** The search covers only the catalog of the user (DIS-2.1): references, labels, descriptions, synonyms, translations and `ai_context` (DIS-10.1).
- **DIS-4.2.** The search ignores case and accents, and tolerates typos. The algorithm is deterministic: the same catalog and the same text give the same results in the same order.
- **DIS-4.2a.** **Words.** A text is compared after Unicode normalization NFKD, without its combining marks, in full case folding, and split into words at every character that is neither a letter nor a digit. A text without words answers `ACC_DIS_REQUEST_INVALID`. An element is a result when every word searched matches a word of its texts, in one of these classes, from best to worst: `0` equal; `1` the word of the element starts with it; `2` the word of the element contains it, from 3 characters; `3` a typo: an optimal string alignment distance of 1 for a searched word of 4 to 7 characters, or of at most 2 from 8 characters.
- **DIS-4.2b.** **Which text.** Each word also has the place where it matched: `0` reference or label, in any language; `1` synonym; `2` description; `3` any other string of `ai_context`. The match of a word is its best pair (class, place), the class first. The match of an element is the list of its pairs, worst first, compared in order; the smaller is the better.
- **DIS-4.3.** Order of the results: first by match; at equal match, by usage; at equal usage, by reference.
- **DIS-4.4.** Usage is general counts from the usage statistics (AUD-8.5), without identities. It only orders elements the user already sees.
- **DIS-4.4a.** **Which usage.** The count of a metric or a field is the sum of `requests` of its name (AUD-8.5a) over the 30 whole UTC days before the day of the first page **[Default]**; a dataset counts zero. The day travels in the cursor, so that the pages of one search keep one order. When the usage cannot be read, every count is zero and the search still answers.
- **DIS-4.5.** The search text has a maximum of 200 characters, and the results are delivered in pages of 50 at most **[Default]**.
- **DIS-4.5a.** **Request and answer.** `POST /v1/catalog/search` takes `{"text", "limit", "cursor"}`; `limit` and `cursor` are optional, and `limit` goes from 1 to `search_page_size`, its value when absent. Datasets, fields and metrics are searched. It answers `{"catalog_version", "model", "language", "matches", "next_cursor"}`; each match is `{"kind", "reference", "id", "label", "description", "matched_in"}`, with `matched_in` one of `name`, `synonym`, `description` and `ai_context`, the place of its worst word. No count of results is given.
- **DIS-4.6.** The searched text is written to the audit log in the sealed part, because it may contain personal data.

## DIS-9 Search by value

- **DIS-9.1.** The administrator declares in the configuration which fields are searchable by value. No field is searchable by default.
- **DIS-9.1a.** At most 20 fields are declared; more is `value not allowed` on `discover.value_search_fields`. One search costs one request per field in the limits of the user (DIS-9.4a), so the list is kept short on purpose. Before reading the first list, Accipiter checks that the requests per minute left to the user are enough for all of them; if not, it answers `ACC_LIM_RATE` and reads none.
- **DIS-9.2.** A field marked as personal data MUST NOT be declarable as searchable; the configuration is invalid (the mark comes from AUD-4.5).
- **DIS-9.2a.** **When it is checked.** The list is checked against the active model and the adopted publication, at start and at each change of either. A field is **not searchable** when it does not exist, its logical type is not `text`, or it is personal (AUD-4.5). At start, one that is not searchable stops the start with `ACC_DIS_VALUE_SEARCH_FIELD_INVALID` and its reference; without an active model or a publication the check waits for them. After the start nothing stops: the field leaves the search from that change on, with the alarm `value_search_field_excluded`, and returns when it is searchable again.
- **DIS-9.3.** A searchable field with more than 10 000 distinct values **[Default]** is excluded from the search by value, with the alarm `value_search_field_too_large` for the administrator (OPS-5.7).
- **DIS-9.4.** The list of values of each searchable field is obtained with DIS-5, with the security context of the user who searches. Accipiter MUST NOT copy values to a separate index or share lists between different permission profiles. The result cache, with its Menura key, already avoids repeating the query.
- **DIS-9.4a.** **How it runs.** `POST /v1/values/search` takes `{"text"}`, at most `search_max_chars` characters with at least 2 letters or digits. Every declared field that is in the catalog of the user is read in the order of the configuration, over the same model and publication, asking for one value more than `value_search_max_distinct`. Each of those lists is a request of its own, with its `request_id`, its records, its receipt and its cost in the limits. A field with more values is excluded for this answer. If one list fails, the whole function answers that error.
- **DIS-9.4b.** **Which values match.** A value matches when, compared as in DIS-4.2a, its text contains the searched text, spaces included. Values are matched in the order of the list and the search ends at `value_search_max_matches`.
- **DIS-9.5.** The response states, for each match: the field, the value and the dataset. 20 matches at most **[Default]**. It answers `{"matches", "excluded_fields"}`: each match is `{"field", "dataset", "value", "request_id"}`, with the `request_id` of its list, whose receipt accredits the value; `excluded_fields` names only fields of the catalog of the user (DIS-1.2).
- **DIS-9.6.** It requires `accipiter:query` in addition to `accipiter:discover`.

## Fields, configuration and codes

```toml
[discover]
search_max_chars = 200
search_page_size = 50
values_max = 1000
value_search_max_distinct = 10000
value_search_max_matches = 20
value_search_fields = ["geography.department", "geography.zone"]   # Menura references
```

| Code | Rule | Class |
|---|---|---|
| `ACC_DIS_SEARCH_TOO_LONG` | DIS-4.5 | `invalid_request` |
| `ACC_DIS_VALUE_SEARCH_FIELD_INVALID` | DIS-9.2 | Does not start |
| `ACC_DIS_VALUE_SEARCH_FIELD_TOO_LARGE` | DIS-9.3 | Alarm |

## Test cases

| # | Case | Expected result | Rule |
|---|---|---|---|
| 1 | A search for "colection" | Finds "collection" | DIS-4.2 |
| 2 | The same search twice | Same order | DIS-4.2 |
| 3 | A personal field declared as searchable | Accipiter does not start | DIS-9.2 |
| 4 | A search for "Cochabamba" by value | Returns the field "department" | DIS-9.5 |
| 5 | A search by value for a value the user cannot see | Zero results | DIS-9.4 |
| 6 | A searchable field with 50 000 values | Excluded, with an alarm | DIS-9.3 |
| 15 | Search by value over 5 visible fields with 4 requests left in the minute | `ACC_LIM_RATE`; no list is read and no `request` record of a list exists | DIS-9.1a |
| 16 | "potosi" by value over "Potosí" | It matches | DIS-9.4b |
| 13 | A new publication marks as personal the column of a declared field | The field leaves the search at once; alarm `value_search_field_excluded`; serving continues | DIS-9.2a |
| 14 | A declared field of type `integer` | Accipiter does not start | DIS-9.2a |
| 8 | "facturacion" over a metric labeled "Facturación" and one described "Facturación por zona" | Both; first the one of the label | DIS-4.2b, DIS-4.3 |
| 9 | "enrgy" (5 characters) and "nrg" over "energy" | The first finds it as a typo; the second does not | DIS-4.2a |
| 10 | Two equal matches, one with more requests in the last 30 days | First the more used; the second page keeps the order although a new day began | DIS-4.4a |
| 11 | Search by value over two declared fields, one not visible to the user | One request in the audit log; the other field is not named | DIS-9.4a, DIS-9.5 |
| 12 | A search of only `"--"` | `ACC_DIS_REQUEST_INVALID` on `/text` | DIS-4.2a |
| 7 | Search by value from two permission profiles | They do not share lists | DIS-9.4 |
