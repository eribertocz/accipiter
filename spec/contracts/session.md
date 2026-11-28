# Contract: `accipiter.session`

## Purpose

The description of a session, returned when it is opened, described or renewed.

## Depends on

[`README.md`](README.md) (CON-1), [`../behavior/session/tickets.md`](../behavior/session/tickets.md) (SES-3.7, SES-3.8, SES-5).

## Fields, configuration and codes

| Field | Required | Type | Detail |
|---|---|---|---|
| `contract`, `contract_version` | Yes | string | `accipiter.session` |
| `session_id` | Yes | string | UUID version 7; the `jti` of the ticket |
| `kind` | Yes | string | `current` or `past` (SES-4.3) |
| `model` | Yes | string | Identifier of the pinned model version |
| `manifest_id` | Yes | string | Pinned publication |
| `published_at` | Yes | string | Instant of the publication, RFC 3339 |
| `reference_time` | Yes | string | RFC 3339 with microseconds and offset |
| `time_zone` | Yes | string | IANA name |
| `expires_at` | Yes | string | RFC 3339, UTC |
| `expiry_shortened` | Yes | boolean | `true` if the expiry was shortened by SES-3.7 |
| `has_live_tables` | Yes | boolean | SES-5.1, SES-8.1 |
| `ticket` | Only when opening or renewing | string | The session ticket (JWS) |
| `changed` | Only when renewing | array of string | `data`, `model` or both (SES-5.3) |

It carries no physical names and no versions per table (SES-5.1).
