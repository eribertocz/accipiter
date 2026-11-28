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
| `limits` | Yes | object | Limits of that lane and current consumption (LIM-11.1) |
| `result_formats` | Yes | array of string | `arrow`, `json` |
| `business_time_zone` | Yes | string | IANA name |
| `client_time_zone_allowed` | Yes | boolean | SES-3.3 |
| `max_session_seconds` | Yes | integer | SES-3.6 |

It contains nothing of the model or of the business, and reveals no issuers, other lanes,
internal addresses or data store versions (DIS-7.2, DIS-7.3).
