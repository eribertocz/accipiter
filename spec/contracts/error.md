# Contract: `accipiter.error`

## Purpose

The document that represents every error, through any door.

## Depends on

[`README.md`](README.md) (CON-1), [`../behavior/errors.md`](../behavior/errors.md) (ERR-2, ERR-3).

## Fields, configuration and codes

```json
{
  "contract": "accipiter.error",
  "contract_version": "1.0.0",
  "code": "EQRY-04",
  "class": "invalid_query",
  "source": "menura",
  "message": "…",
  "request_id": "0193a1b2-7c3d-7e4f-8a5b-6c7d8e9f0a1b",
  "location": "/query/limit",
  "diagnostics": [
    { "code": "EQRY-04", "message": "…", "location": "/query/limit" }
  ]
}
```

`source` is `accipiter` or `menura`. `retry_after_seconds` appears only in the classes that
require it (ERR-2.4).

The document of `ACC_NOT_YET_AVAILABLE` from the API door carries two additional properties,
which the schema allows: `operation`, the `operationId` of the API description, and
`available_in`, the version that adds the operation (API-2.11, RDM-4.1).
