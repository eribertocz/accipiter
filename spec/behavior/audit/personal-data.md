# Audit log: personal data in filters

## Purpose

When the value of a filter may be written in clear text in the audit log, and how Accipiter
decides that a field or a metric holds personal data.

## Depends on

[`records.md`](records.md) (AUD-3), [`chain-and-seals.md`](chain-and-seals.md) (AUD-5), [`../session/publications.md`](../session/publications.md) (SES-6).

## AUD-4 Personal data in filters

- **AUD-4.1.** In the clear-text part, the value of a filter is written only if none of the fields it compares is marked as personal data. If one is marked, or if it cannot be determined, the mark `"<masked>"` is written instead of the value.
- **AUD-4.2.** The operator and the fields of the filter are always written.
- **AUD-4.3.** The values of the user's attributes are never written in clear text; only their names.
- **AUD-4.4.** Masking happens when writing. Reading the audit log decrypts nothing.
- **AUD-4.5.** **Origin of the mark.** Neither the model nor the catalog of Menura has a personal-data mark: the labels belong to Mergus, per column, in its manifest (MG-REQ-1037, manifest contract 1.1.0 and later): the optional member `pii` of each table, an array of `{column, labels}`, where `labels` holds `pii`, `pseudonymized` or both. A column is **personal** if it is listed there with any label: a pseudonymized value still identifies a person to whoever holds the key. Accipiter derives the mark so: a field **or a metric** of the model is personal if any entry `{source, column}` of its `physical_inputs` (function `dependencies` of Menura, DEP-3.6, DEP-3.7) is a personal column of the manifest table whose `name` equals that `source` (as EXD-4.1 finds the table of a `source`). A metric counts even though it returns a number: `COUNT(DISTINCT email)` reads personal data. **[Verified: Menura specification author, correct and conservative, 2026-11-28; form of the labels read in Mergus v0.7.0, 2026-12-19]**
- **AUD-4.6.** **Matching correctly.** A column of `physical_inputs` and a column of `pii` match when they are equal after removing one pair of surrounding double quotes from each and lower-casing their ASCII letters. A difference of case or of quoting cannot let a column pass unmarked; two columns that differ only in case are both marked.
- **AUD-4.7.** **Over-marking, on purpose.** A field computed from a personal column (for example, its length) is marked. For masking, that is the safe side.
- **AUD-4.8.** Menura lists in the `physical_inputs` of a field also the columns that the visibility of its dataset reads (DEP-3.5, DEP-3.6). A personal column read only by an access rule or a join therefore marks the fields of that dataset too: over-marking, as AUD-4.7. The masking concerns only the members of the user's filters, which name fields and metrics.
- **AUD-4.9.** If it cannot be determined for a field or a metric, it is treated as personal: `dependencies` gives no entry for it, an entry of its `physical_inputs` names a `source` that no table of the manifest has, or the manifest was read with a contract version older than 1.1.0. A manifest table without the member `pii` has no personal column (MG-REQ-1037.1).
- **AUD-4.10.** **Recomputing.** The table of marks is recomputed when the active model changes (`model_hash`) **or** when a publication is adopted. Both are needed: `dependencies` does not depend on the catalog, so a change of tags in Mergus is not visible from Menura.
- **AUD-4.11.** **Members of `asked.filters`.** Accipiter never reads the filter expression (PRI-5). `asked.filters` is copied from the `filter_terms` of the compiled plan (PLN-9 of Menura 1.6.0, compiled-plan contract 1.5.0), one entry per term and in its order, for both forms (`query` and `sql`). Each entry is `{"fields", "operator", "values", "inlined"}`: `fields` is the term's `objects` without the prefix `field:` (`<dataset>.<field>`, normalized as Menura writes it), in its order; `operator` is the term's `operator`; `values` holds, for each position of the term's `parameters` and in its order, the `value` of that parameter of the plan as bound, or `"<masked>"` (AUD-4.12); `inlined` is the term's `inlined`. A literal written inline (E6-4.11 of Menura) has no position, so it is never written. A plan with no term gives `[]`. Nesting (`AND`, `OR`, `NOT`), comparisons between two fields, row-policy conditions, comparisons with a user attribute and the comparisons that Menura lists in no term, such as those inside a nested query of the SQL form, are not written (AUD-4.3).
- **AUD-4.12.** **Masking an entry.** The marks of AUD-4.5 to AUD-4.9 are looked up for each object of the term (`field:<dataset>.<field>`, as `dependencies` writes it). If any of its fields is personal, or has no entry in `dependencies`, every item of `values` is `"<masked>"`; otherwise every item is the bound value. `fields`, `operator` and `inlined` are always written (AUD-4.2). The values stay in the sealed request (AUD-3.2).

## Test cases

| # | Case | Expected result | Rule |
|---|---|---|---|
| 1 | A filter over a field marked as personal | The value appears masked | AUD-4.1 |
| 2 | The user's attribute `zone` | Only its name in clear text | AUD-4.3 |
| 3 | A filter over a metric `COUNT(DISTINCT email)` | Value masked | AUD-4.5 |
| 4 | A model that writes the column in a different case than the manifest | It is marked all the same | AUD-4.6 |
| 5 | Mergus changes the tags without the model changing | The marks are updated when the publication is adopted | AUD-4.10 |
| 6 | A column labelled only `pseudonymized` | Personal: the value appears masked | AUD-4.5 |
| 7 | The example `with_pii.json` of Mergus v0.7.0 and a model over it | Exactly the fields and metrics that read its labelled columns are marked | AUD-4.5 |
| 8 | A field whose column is written `"Email"` in the model and `email` in the manifest | Marked | AUD-4.6 |
| 9 | A field over a dataset whose access rule reads a personal column | Marked | AUD-4.8 |
| 10 | A `source` of `physical_inputs` that no manifest table has | The field is treated as personal | AUD-4.9 |
| 11 | A manifest table without the member `pii` | None of its columns is personal | AUD-4.9 |
| 12 | A query with the filter `zone = 'North' AND email LIKE '%@example.org'`, `email` personal | Two entries in order: `{"fields": ["customers.zone"], "operator": "=", "values": ["North"], "inlined": false}` and the `LIKE` entry with `"values": ["<masked>"]` | AUD-4.11, AUD-4.12 |
| 13 | A term over a function of a personal and a non-personal field | Every value masked | AUD-4.12 |
| 14 | A query without a filter, and the same question in the SQL form | `asked.filters` is `[]`; the SQL form gives the same entries as the query form | AUD-4.11 |
| 15 | A term whose value is inlined (closed set) | The entry has `"inlined": true` and no value for the inlined literal | AUD-4.11 |
