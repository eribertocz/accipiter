# Audit log: personal data in filters

## Purpose

When the value of a filter may be written in clear text in the audit log, and how Accipiter
decides that a field or a metric holds personal data.

## Depends on

[`records.md`](records.md) (AUD-3), [`chain-and-seals.md`](chain-and-seals.md) (AUD-5), [`../session/publications.md`](../session/publications.md) (SES-6).

## AUD-4 Personal data in filters

- **AUD-4.1.** In the clear-text part, the value of a filter is written only if the filtered field is **not** marked as personal data. If it is marked, or if it cannot be determined, the mark `"<masked>"` is written instead of the value.
- **AUD-4.2.** The operator and the field of the filter are always written.
- **AUD-4.3.** The values of the user's attributes are never written in clear text; only their names.
- **AUD-4.4.** Masking happens when writing. Reading the audit log decrypts nothing.
- **AUD-4.5.** **Origin of the mark.** Neither the model nor the catalog of Menura has a personal-data mark: the tag belongs to Mergus, per column, in its manifest (MG-REQ-1037). Accipiter derives it so: a field **or a metric** of the model is personal if any of the columns of its `physical_inputs` (function `dependencies` of Menura) is tagged as personal in the manifest. A metric counts even though it returns a number: `COUNT(DISTINCT email)` reads personal data. **[Verified: Menura specification author, correct and conservative, 2026-11-28]** **[To verify]**
- **AUD-4.6.** **Matching correctly.** The source and the column are matched normalized as in the catalog of Menura (CAT-4), never as written in the model. A difference of case or of quoting cannot let a column pass unmarked.
- **AUD-4.7.** **Over-marking, on purpose.** A field computed from a personal column (for example, its length) is marked. For masking, that is the safe side.
- **AUD-4.8.** Columns read only by access rules or by joins appear in the dataset, not in a field. They do not affect the masking of the user's filters, which name only fields and metrics.
- **AUD-4.9.** If it cannot be determined for a field or a metric (no columns, or no tags in the manifest), it is treated as personal.
- **AUD-4.10.** **Recomputing.** The table of marks is recomputed when the active model changes (`model_hash`) **or** when a publication is adopted. Both are needed: `dependencies` does not depend on the catalog, so a change of tags in Mergus is not visible from Menura.

## Test cases

| # | Case | Expected result | Rule |
|---|---|---|---|
| 1 | A filter over a field marked as personal | The value appears masked | AUD-4.1 |
| 2 | The user's attribute `zone` | Only its name in clear text | AUD-4.3 |
| 3 | A filter over a metric `COUNT(DISTINCT email)` | Value masked | AUD-4.5 |
| 4 | A model that writes the column in a different case than the manifest | It is marked all the same | AUD-4.6 |
| 5 | Mergus changes the tags without the model changing | The marks are updated when the publication is adopted | AUD-4.10 |

## Open verification

- AUD-4.5: the exact form of the personal-data tag in the Mergus manifest.
