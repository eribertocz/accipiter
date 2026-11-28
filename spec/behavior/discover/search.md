# Discover: search and search by value

## Purpose

How a user finds a metric or a field by text, and how a user finds which field holds a given
value, without either ever revealing something the user cannot see.

## Depends on

[`catalog.md`](catalog.md) (DIS-2.1), [`values-and-freshness.md`](values-and-freshness.md) (DIS-5), [`../audit/reading-and-expiry.md`](../audit/reading-and-expiry.md) (AUD-8.5), [`../audit/personal-data.md`](../audit/personal-data.md) (AUD-4.5).

## DIS-4 Search

- **DIS-4.1.** The search covers only the catalog of the user (DIS-2.1): references, labels, descriptions and `ai_context`.
- **DIS-4.2.** The search ignores case and accents, and tolerates typos. The algorithm is deterministic: the same catalog and the same text give the same results in the same order.
- **DIS-4.3.** Order of the results: first by match; at equal match, by usage; at equal usage, by reference.
- **DIS-4.4.** Usage is general counts from the usage statistics (AUD-8.5), without identities. It only orders elements the user already sees.
- **DIS-4.5.** The search text has a maximum of 200 characters, and the results are delivered in pages of 50 at most **[Default]**.
- **DIS-4.6.** The searched text is written to the audit log in the sealed part, because it may contain personal data.

## DIS-9 Search by value

- **DIS-9.1.** The administrator declares in the configuration which fields are searchable by value. No field is searchable by default.
- **DIS-9.2.** A field marked as personal data MUST NOT be declarable as searchable; the configuration is invalid (the mark comes from AUD-4.5).
- **DIS-9.3.** A searchable field with more than 10 000 distinct values **[Default]** is excluded from the search by value, with an alarm for the administrator.
- **DIS-9.4.** The list of values of each searchable field is obtained with DIS-5, with the security context of the user who searches. Accipiter MUST NOT copy values to a separate index or share lists between different permission profiles. The result cache, with its Menura key, already avoids repeating the query.
- **DIS-9.5.** The response states, for each match: the field, the value and the dataset. 20 matches at most **[Default]**.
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
| 7 | Search by value from two permission profiles | They do not share lists | DIS-9.4 |
