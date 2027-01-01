# Contract: `accipiter.receipt`

## Purpose

The user-level receipt, as it is before being signed as a JWS.

## Depends on

[`README.md`](README.md) (CON-1), [`../behavior/receipt/user-receipt.md`](../behavior/receipt/user-receipt.md) (RCP-2, RCP-4), [`../behavior/receipt/result-fingerprint.md`](../behavior/receipt/result-fingerprint.md) (RCP-3).

## Fields, configuration and codes

```json
{
  "contract": "accipiter.receipt",
  "contract_version": "1.1.0",
  "receipt_id": "0193a1b2-7c3d-7e4f-8a5b-6c7d8e9f0a1b",
  "session_id": "0193a1b0-…",
  "computed_at": "2026-11-28T12:00:03.120000Z",
  "delivered_at": "2026-11-28T12:07:41.002000Z",
  "cache": true,
  "model": "…",
  "manifest_id": "…",
  "data_versions_hash": "sha256:…",
  "reference_time": "2026-11-28T08:00:00.000000-04:00",
  "time_zone": "America/La_Paz",
  "confidence": "verifiable",
  "notices": [],
  "freshness": { "published_at": "2026-11-28T06:00:00Z", "data_as_of": "2026-11-28T05:40:00Z" },
  "repeatable_until": "2026-12-05T06:00:00Z",
  "columns": [
    { "name": "energy_kwh", "label": "Billed energy", "description": "…", "unit": "kWh" }
  ],
  "permissions_notice": "This result reflects your access permissions.",
  "result": { "rows": 12, "fingerprint": "acc-fp2:…", "page_fingerprint": null },
  "engine": { "dialect": "duckdb", "version": "…" },
  "audit_link": { "chain_id": "…", "seq": 48213, "hash": "sha256:…" }
}
```

`fingerprint` names its algorithm before the colon (RCP-3.4a). From contract 1.1.0 (0.11.0) it is
`acc-fp2`; the receipts of earlier versions, of contract 1.0.0, hold `acc-fp1`.

`confidence` is the trust status of RCP-2.4 and `notices` the warnings of RCP-2.5.
