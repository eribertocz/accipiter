# Format: session summary

## Purpose

The exact form of the session summary of RCP-6.8: the signed document that lists the receipts of
one person in one session, with what the session pinned. Like the session ticket, it is a signed
token, not a contract document: it is identified by its `typ` and carries no `contract` member.

## Depends on

[`README.md`](README.md) (CON-1), [`receipt.md`](receipt.md), [`session-ticket.md`](session-ticket.md), [`../behavior/receipt/levels-and-functions.md`](../behavior/receipt/levels-and-functions.md) (RCP-6.8, RCP-6.8a), [`../behavior/receipt/user-receipt.md`](../behavior/receipt/user-receipt.md) (RCP-4).

## Fields, configuration and codes

The summary is a JWS in compact serialization, written as the receipt is (RCP-4.1): the header
and the payload in their RFC 8785 canonical form, the signature Ed25519 with the receipt key
(RCP-4.2), so that the keys published at `/.well-known/accipiter-receipt-keys` verify it.

Header:

| Member | Type | Value |
|---|---|---|
| `alg` | string | `EdDSA` |
| `typ` | string | `accipiter-session-summary+jws` |
| `kid` | string | RFC 7638 thumbprint of the receipt key, as in RCP-4.3 |

Payload:

| Member | Type | Value |
|---|---|---|
| `session_id` | string | The `jti` of the session ticket |
| `issued_at` | string | RFC 3339, UTC, microseconds: the instant the summary was signed, from the injected clock |
| `pinned` | object | `model`, `manifest_id`, `reference_time` and `time_zone` of the ticket (`model`, `manifest`, `ref`, `tz`) |
| `receipts` | array | One entry per receipt kept (RCP-6.8a): `receipt_id`, `delivered_at` and `fingerprint` (`result.fingerprint`) of the receipt, sorted by `delivered_at`, then by `receipt_id` in byte order |

The payload names no person: the identity is that of whoever holds the session, as in the
user-level receipt (RCP-1.4).

Schema of the decoded header and payload:

```json
{
  "$schema": "https://json-schema.org/draft/2020-12/schema",
  "title": "Session summary, decoded (RCP-6.8a)",
  "type": "object",
  "required": ["header", "payload"],
  "properties": {
    "header": {
      "type": "object",
      "required": ["alg", "typ", "kid"],
      "properties": {
        "alg": { "const": "EdDSA" },
        "typ": { "const": "accipiter-session-summary+jws" },
        "kid": { "type": "string", "pattern": "^[A-Za-z0-9_-]{43}$" }
      }
    },
    "payload": {
      "type": "object",
      "required": ["session_id", "issued_at", "pinned", "receipts"],
      "properties": {
        "session_id": { "type": "string", "minLength": 1 },
        "issued_at": { "type": "string", "format": "date-time" },
        "pinned": {
          "type": "object",
          "required": ["model", "manifest_id", "reference_time", "time_zone"],
          "properties": {
            "model": { "type": "string", "minLength": 1 },
            "manifest_id": { "type": "string", "minLength": 1 },
            "reference_time": { "type": "string", "format": "date-time" },
            "time_zone": { "type": "string", "minLength": 1 }
          }
        },
        "receipts": {
          "type": "array",
          "items": {
            "type": "object",
            "required": ["receipt_id", "delivered_at", "fingerprint"],
            "properties": {
              "receipt_id": { "type": "string", "minLength": 1 },
              "delivered_at": { "type": "string", "format": "date-time" },
              "fingerprint": { "type": "string", "pattern": "^acc-fp1:" }
            }
          }
        }
      }
    }
  }
}
```

Example, decoded (the key and the fingerprints are invented):

```json
{
  "header": {
    "alg": "EdDSA",
    "kid": "P7IdLIpiTZiFaIoOSqbX3JrSyps3hvZ4Y2SieP96XIY",
    "typ": "accipiter-session-summary+jws"
  },
  "payload": {
    "issued_at": "2026-11-28T12:30:00.000000Z",
    "pinned": {
      "manifest_id": "m-2026-11-28-01",
      "model": "mh-4f2a",
      "reference_time": "2026-11-28T08:00:00.000000-04:00",
      "time_zone": "America/La_Paz"
    },
    "receipts": [
      {
        "delivered_at": "2026-11-28T12:07:41.002000Z",
        "fingerprint": "acc-fp1:3b1c",
        "receipt_id": "0193a1b2-7c3d-7e4f-8a5b-6c7d8e9f0a1b"
      }
    ],
    "session_id": "0193a1b0-1111-7222-8333-444455556666"
  }
}
```

**Compatibility.** A later version MAY add a payload member only as an optional one, and a reader
ignores members it does not know; any other change requires a major version.
