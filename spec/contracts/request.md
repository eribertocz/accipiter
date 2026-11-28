# Contract: `accipiter.request`

## Purpose

The single document every door builds from its own input and hands to the core.

## Depends on

[`README.md`](README.md) (CON-1), [`../behavior/request-path.md`](../behavior/request-path.md) (REC-2, REC-10).

## Fields, configuration and codes

| Field | Required | Type | Detail |
|---|---|---|---|
| `contract` | Yes | string | `accipiter.request` |
| `contract_version` | Yes | string | Semantic version |
| `query` | One of the two | object | Wide-table form of Menura, without its envelope |
| `sql` | One of the two | string | SQL form of Menura |
| `time_zone` | No | string | IANA name (REC-2.6) |
| `reference_time` | No | string | RFC 3339 instant with offset (REC-2.7) |
| `session` | No | string | Session ticket |
| `result_format` | No | string | `arrow` (default) or `json` |
| `idempotency_key` | No | string | REC-10.1 |
| `allow_background` | No | boolean | `false` by default |

**Canonical form (REC-10.5):** the request serialized as canonical JSON (RFC 8785), with default
values already applied and without `idempotency_key`.
