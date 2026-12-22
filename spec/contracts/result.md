# Contract: `accipiter.result`

## Purpose

The document that carries a result in the `json` format, and how each logical type is written
in JSON without loss.

## Depends on

[`README.md`](README.md) (CON-1), [`receipt.md`](receipt.md), [`../behavior/request-path.md`](../behavior/request-path.md) (REC-2.8, REC-2.9), [`../doors/api/query.md`](../doors/api/query.md) (API-4.1).

## Fields, configuration and codes

```json
{
  "contract": "accipiter.result",
  "contract_version": "1.0.0",
  "request_id": "…",
  "columns": [
    { "name": "zone", "type": "text", "nullable": false },
    { "name": "energy_kwh", "type": "decimal", "nullable": true, "precision": 18, "scale": 2 }
  ],
  "rows": [ ["North", "1250000.50"], ["South", "987654.00"] ],
  "receipt": "<JWS>"
}
```

`may_have_more`, a boolean, comes only in the answer of "values of a field" (DIS-5.3a), from the
contract version 1.1.0.

Each column has `name`, `type`, `nullable` (always written) and the parameters of its logical type. `type` is the
`kind` of the logical type of the column in the plan's `result_schema` (CAT-4.1 of Menura), and
the parameters keep Menura's names: `bits` and `signed` (`integer`), `precision` and `scale`
(`decimal`), `bits` (`float`), `precision` and `with_time_zone` (`timestamp`), and `element`, a
logical type written the same way without `name` and `nullable` (`list`). The values follow the
executor contract of Menura (EXE-3) and are written as follows.

| `type` | In JSON |
|---|---|
| `boolean` | `true` or `false` |
| `integer` | A number if its absolute value is at most 2^53 − 1; otherwise a string of decimal digits with a leading `-` when negative |
| `decimal` | A string with exactly `scale` digits after the point, a leading `-` when negative, no `+`, no exponent and no leading zeros before a non-zero integer part |
| `float` | The shortest number that reads back to the same value (RFC 8785, section 3.2.2.3); `NaN` and the infinities as the strings `"NaN"`, `"Infinity"` and `"-Infinity"` (EXE-3.4) |
| `text` | A string |
| `binary` | A string in base64 with padding (RFC 4648, section 4) |
| `uuid` | The canonical lower-case text of 36 characters |
| `date` | `YYYY-MM-DD` |
| `time` | `HH:MM:SS.ffffff`, always six fraction digits |
| `timestamp`, with time zone | RFC 3339 in UTC with `Z`, with 0, 3, 6 or 9 fraction digits for precision `s`, `ms`, `us` or `ns` |
| `timestamp`, without time zone | The same form without `Z` |
| `interval` | An object `{"months": m, "days": d, "nanoseconds": "n"}`: `m` and `d` numbers, `n` a string of decimal digits |
| `list` | An array whose elements follow the form of `element` |
| Any type, a null value | `null` |
