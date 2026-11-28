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
  "columns": [ { "name": "zone", "type": "string" }, { "name": "energy_kwh", "type": "decimal" } ],
  "rows": [ ["North", "1250000.50"], ["South", "987654.00"] ],
  "receipt": "<JWS>"
}
```

| Logical type | In JSON |
|---|---|
| Integer | A number if it fits in 53 bits; otherwise a string |
| Decimal | A string, with all its digits |
| Floating point | A number; `NaN` and infinities as the strings `"NaN"`, `"Infinity"`, `"-Infinity"` |
| Date, instant | An ISO 8601 / RFC 3339 string |
| Null | `null` |
