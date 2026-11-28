# Jobs: export

## Purpose

How a result is exported to a file, and how that file is downloaded.

## Depends on

[`background.md`](background.md) (JOB-3), [`../receipt/levels-and-functions.md`](../receipt/levels-and-functions.md) (RCP-7), [`../audit/records.md`](../audit/records.md) (AUD-2.1a).

## JOB-5 Export

- **JOB-5.1.** It requires `accipiter:query` and `accipiter:export`.
- **JOB-5.2.** Formats: Parquet and Arrow file. CSV and spreadsheets are not offered **[Default: columnar formats, with exact types]**.
- **JOB-5.3.** The file carries its receipt inside (RCP-7).
- **JOB-5.4.** The download requires the token of the owner, passes through JOB-3 and is recorded in the audit log with the purpose `export_download` (AUD-2.1a). There are no download links that work without a token.
- **JOB-5.5.** The export has its own maximums of rows and of bytes, which do not exceed those of the lane `background`.
- **JOB-5.6.** The exported file is not stored in the result cache.

## Fields, configuration and codes

| Code | Rule | Class |
|---|---|---|
| `ACC_JOB_EXPORT_FORMAT` | JOB-5.2 | `invalid_request` |

## Test cases

| # | Case | Expected result | Rule |
|---|---|---|---|
| 1 | An export to Parquet | The file contains the receipt | JOB-5.3 |
| 2 | A download with no token | 401 | JOB-5.4 |
| 3 | A download | An `export_download` audit record | JOB-5.4 |
| 4 | An export without `accipiter:export` | 403 | JOB-5.1 |
