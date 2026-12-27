# Format: session ticket

## Purpose

The exact form of the session ticket: its JOSE header and its claims, how Accipiter writes them
and how it reads them. The ticket is a signed token, not a contract document: it is identified by
its `typ` and carries no `contract` member.

## Depends on

[`README.md`](README.md) (CON-1), [`../behavior/session/tickets.md`](../behavior/session/tickets.md) (SES-2, SES-3.5, SES-3.6), [`../behavior/admin/operations.md`](../behavior/admin/operations.md) (ADM-8.3), [`../behavior/receipt/user-receipt.md`](../behavior/receipt/user-receipt.md) (RCP-4.3).

## Fields, configuration and codes

The ticket is a JWS in compact serialization (RFC 7515, section 7.1): three parts separated by
`.`, each base64url without padding (RFC 4648, section 5). The header and the payload decode to
UTF-8 JSON objects with no repeated member name. Accipiter writes each of them in its RFC 8785
canonical form, so that the same session gives the same bytes (ENG-4.1). The signature is
Ed25519 (RFC 8037) over the first two parts, as RFC 7515 defines.

Header:

| Member | Type | Value |
|---|---|---|
| `alg` | string | `EdDSA` |
| `typ` | string | `accipiter-session+jwt`, compared byte for byte |
| `kid` | string | RFC 7638 thumbprint (SHA-256) of the public key as the JWK `{"crv":"Ed25519","kty":"OKP","x":…}`, base64url without padding: 43 characters, as in RCP-4.3 |

Claims:

| Claim | Type | Value |
|---|---|---|
| `iss` | string | `identity.resource` of this Accipiter |
| `jti` | string | Session identifier: a UUID version 7, lower case with hyphens |
| `issuer_id` | string | `id` of the issuer that validated the owner's access token (IDN-2.2) |
| `sub` | string | Subject of the owner's access token |
| `iat` | integer | NumericDate (RFC 7519): whole seconds since 1970-01-01T00:00:00Z, the instant of issue truncated toward the past |
| `exp` | integer | NumericDate: the expiry (SES-3.6, SES-3.7); greater than `iat` |
| `env` | string | The value of `mergus.environment` |
| `model` | string | Identifier of the pinned model version |
| `manifest` | string | Pinned `manifest_id` of Mergus |
| `ref` | string | `reference_time` (SES-3.5): the text the client sent, an RFC 3339 instant with offset, or a default in UTC with exactly six fractional digits and `Z` |
| `tz` | string | IANA name of the time zone |
| `kind` | string | `current` or `past` |
| `short` | boolean | `true` when the expiry was shortened (SES-3.6, SES-3.7): the `expiry_shortened` of the description (`session.md`) |

**Reading.** A ticket is malformed (`ACC_SES_TICKET_MALFORMED`, SES-2.6) when it is not three
parts, a part is not base64url without padding, the header or the payload is not a UTF-8 JSON
object without repeated names, the header has `crit`, or a member of the tables is missing, of
another JSON type or not of its form (an integer is a JSON number without fraction or exponent;
`jti` a UUID; `ref` an RFC 3339 instant with offset; `kind` one of its two values). A member of
the right form but with another value fails its own check of SES-2.4: `typ`, `alg`, `kid`,
`iss`, `env`, `exp`, then `issuer_id` and `sub` for the owner. Header members and claims that the
tables do not name are ignored when read and never issued.

**Compatibility.** Before 1.0.0 this format MAY change in a minor version, and a ticket of an earlier
one is then not valid (ADM-8.3). From 1.0.0, a later version MAY issue an additional claim only if a
version that ignores it gives the same answer to every request with that ticket. Any other change of
this format, including a new required member, requires a major version.

Schema of the decoded header and payload:

```json
{
  "$schema": "https://json-schema.org/draft/2020-12/schema",
  "title": "Session ticket, decoded (SES-2)",
  "type": "object",
  "required": ["header", "payload"],
  "properties": {
    "header": {
      "type": "object",
      "required": ["alg", "typ", "kid"],
      "not": { "required": ["crit"] },
      "properties": {
        "alg": { "const": "EdDSA" },
        "typ": { "const": "accipiter-session+jwt" },
        "kid": { "type": "string", "pattern": "^[A-Za-z0-9_-]{43}$" }
      }
    },
    "payload": {
      "type": "object",
      "required": ["iss", "jti", "issuer_id", "sub", "iat", "exp", "env", "model", "manifest", "ref", "tz", "kind", "short"],
      "properties": {
        "iss": { "type": "string", "minLength": 1 },
        "jti": { "type": "string", "pattern": "^[0-9a-f]{8}-[0-9a-f]{4}-7[0-9a-f]{3}-[89ab][0-9a-f]{3}-[0-9a-f]{12}$" },
        "issuer_id": { "type": "string", "minLength": 1 },
        "sub": { "type": "string", "minLength": 1 },
        "iat": { "type": "integer", "minimum": 0 },
        "exp": { "type": "integer", "minimum": 1 },
        "env": { "type": "string", "minLength": 1 },
        "model": { "type": "string", "minLength": 1 },
        "manifest": { "type": "string", "minLength": 1 },
        "ref": { "type": "string", "format": "date-time" },
        "tz": { "type": "string", "minLength": 1 },
        "kind": { "enum": ["current", "past"] },
        "short": { "type": "boolean" }
      }
    }
  }
}
```

Example, decoded (the key is invented):

```json
{
  "header": {
    "alg": "EdDSA",
    "kid": "P7IdLIpiTZiFaIoOSqbX3JrSyps3hvZ4Y2SieP96XIY",
    "typ": "accipiter-session+jwt"
  },
  "payload": {
    "env": "prod",
    "exp": 1795896000,
    "iat": 1795867200,
    "iss": "https://accipiter.company.example",
    "issuer_id": "corporate",
    "jti": "0193a1b0-1111-7222-8333-444455556666",
    "kind": "current",
    "manifest": "m-2026-11-28-01",
    "model": "mh-4f2a",
    "ref": "2026-11-28T08:00:00.000000-04:00",
    "short": false,
    "sub": "u-1842",
    "tz": "America/La_Paz"
  }
}
```
