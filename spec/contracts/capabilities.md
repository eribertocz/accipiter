# Contract: `accipiter.capabilities`

## Purpose

What this Accipiter can do for the identity that asks.

## Depends on

[`README.md`](README.md) (CON-1), [`../behavior/discover/values-and-freshness.md`](../behavior/discover/values-and-freshness.md) (DIS-7), [`../behavior/limits/lanes-and-fairness.md`](../behavior/limits/lanes-and-fairness.md) (LIM-11.1).

## Fields, configuration and codes

| Field | Required | Type | Detail |
|---|---|---|---|
| `contract`, `contract_version` | Yes | string | `accipiter.capabilities` |
| `accipiter_version` | Yes | string | Semantic version |
| `contracts` | Yes | object | Version of each `accipiter.*` contract |
| `menura_version` | Yes | string | Semantic version |
| `doors` | Yes | array of string | Active doors: `api`, `mcp`, `sql` |
| `functions` | Yes | array of string | Functions available to this identity, by its scopes |
| `lane` | Yes | string | Lane of this identity |
| `limits` | Yes | object | Limits of that lane; from 0.9.0 also `daily_quota_seconds` (LIM-11.1) |
| `usage` | No | object | From 0.9.0 (contract 1.1.0): the current consumption of this identity, `requests_last_minute`, `concurrent_requests` and `quota_seconds_used`, integers, the last one `null` without a quota (LIM-11.1). The schema and the example gain it just before the code does; until then they describe the contract as published |
| `result_formats` | Yes | array of string | `arrow`, `json` |
| `business_time_zone` | Yes | string | IANA name |
| `client_time_zone_allowed` | Yes | boolean | SES-3.3 |
| `max_session_seconds` | Yes | integer | SES-3.6 |
| `jobs` | No | object | From 0.11.0, only when the identity's effective scopes include `accipiter:background` (DIS-7.1): `max_concurrent` and `running` (jobs of this identity), `max_stored_bytes` and `stored_bytes` (its stored results), `result_ttl_seconds`, and `max_stored_bytes_total` (the cap of the installation), all integers (JOB-1.4). The schema and the example gain this member, and the contract moves to version 1.2.0 (CON-1.4), in the same change that implements it; until then they describe the contract as published |

It contains nothing of the model or of the business, and reveals no issuers, other lanes,
internal addresses or data store versions (DIS-7.2, DIS-7.3).
