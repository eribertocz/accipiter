# Identity: attack catalog

## Purpose

The attacks the identity component must resist. Every row is at least one test, and the
security gate of every version runs all of them.

## Depends on

[`token-validation.md`](token-validation.md), [`scopes-and-claims.md`](scopes-and-claims.md), [`responses.md`](responses.md), [`optional.md`](optional.md), [`dev-and-simulator.md`](dev-and-simulator.md).

## Test cases

| # | Case | Expected result | Rule |
|---|---|---|---|
| 1 | A request with no token | 401 with `resource_metadata` | IDN-1.1, IDN-11.3 |
| 2 | Token in the query string | Rejected | IDN-1.5 |
| 3 | Token in a cookie | Rejected | IDN-1.5 |
| 4 | A token larger than 16 KiB | Rejected before parsing | IDN-3.1 |
| 5 | Text that is not a JWT | Rejected | IDN-3.2 |
| 6 | `alg = none` | Rejected | IDN-3.4 |
| 7 | Signed with HS256 using the public key as the secret | Rejected | IDN-3.4 |
| 8 | A `jwk` or `jku` header with a key of the attacker | Ignored; rejected | IDN-3.5 |
| 9 | An unknown `kid`, repeated a thousand times | Rejected; at most one key refresh every 30 s | IDN-4.3 |
| 10 | Signature altered by one byte | Rejected | IDN-3.6 |
| 11 | Content altered, with the original signature | Rejected | IDN-3.6 |
| 12 | An undeclared issuer | Rejected | IDN-3.3 |
| 13 | An issuer equal except for a trailing slash or case | Rejected | IDN-2.3 |
| 14 | A valid token issued for another service | Rejected | IDN-3.7 |
| 15 | An identity token (not an access token) of the same issuer | Rejected by audience | IDN-3.7 |
| 16 | A token expired 61 s ago, with a tolerance of 60 s | Rejected | IDN-3.8 |
| 17 | A token expired 59 s ago, with a tolerance of 60 s | Accepted | IDN-3.8 |
| 18 | `nbf` in the future | Rejected | IDN-3.8 |
| 19 | No `exp` | Rejected | IDN-3.8 |
| 20 | A lifetime of 30 days | Rejected | IDN-3.9 |
| 21 | No `sub` | Rejected | IDN-3.10 |
| 22 | The same `sub` in two issuers | Two different identities | IDN-2.5 |
| 23 | An external issuer whose token carries `accipiter:admin` | The scope is dropped; event recorded | IDN-6.3 |
| 24 | A configuration with `accipiter:admin` in an external issuer | Accipiter does not start | IDN-2.6 |
| 25 | A token with no scopes | Every function that asks for a scope answers 403 | IDN-6.5 |
| 26 | `accipiter:admin` without `accipiter:query`, requesting a query | 403 | IDN-6.4 |
| 27 | The attribute `zone` sent in the body of the request | Ignored; the one of the token holds | IDN-7.2 |
| 28 | A role outside `roles_allow` | Dropped | IDN-7.3 |
| 29 | An attribute required by a policy, missing from the token | Menura error `ESEC-02` | IDN-7.5 |
| 30 | An issuer that does not answer, with stored keys still valid | Validation continues | IDN-4.2 |
| 31 | An issuer that does not answer, with stored keys expired | All its tokens rejected | IDN-4.2 |
| 31a | Tokens with unknown `kid` values for an issuer that does not answer, and at the same time valid tokens of another issuer, and `/healthz` | The valid tokens and `/healthz` are answered without waiting for the issuer | IDN-4.6 |
| 32 | Introspection on and a revoked token | Rejected | IDN-9.1 |
| 33 | Introspection on and the endpoint not answering | Rejected | IDN-9.3 |
| 34 | 21 invalid tokens in one minute from one origin | 429 with `Retry-After` | IDN-11.7 |
| 34a | 21 invalid tokens in one minute from 21 IPv6 addresses of one /64 | The 21st receives 429 with `Retry-After` | IDN-11.7 |
| 34b | 20 invalid tokens in one minute from the IPv4-mapped address `::ffff:192.0.2.1`, then one from `::ffff:192.0.2.2` | The second address is not braked; a 21st from `::ffff:192.0.2.1` or `192.0.2.1` receives 429 | IDN-11.7 |
| 35 | A token invalid by signature and a token invalid by audience | Identical responses for the client | IDN-11.4 |
| 36 | Any rejection | The token appears in no log | IDN-1.7 |
| 37 | Development mode with `environment = "production"` | Accipiter does not start | IDN-12.3 |
| 38 | An administration function requested through the MCP door with a token carrying `accipiter:admin` | Does not exist in that door | IDN-6.7 |
| 39 | A different actor with the same user and the same query | Same authorization and same cache key | IDN-8.2 |
| 40 | An injected internal failure of the identity component | Rejected, never accepted | IDN-1.3 |
| 41 | An issuer whose certificate chains to an authority that is neither of the platform nor of `tls_trust_bundle` | Its keys are not fetched; its tokens are rejected | IDN-2.4, IDN-2.4a |
| 42 | An issuer certified by an authority of `tls_trust_bundle`, outside development mode | Its tokens are validated | IDN-2.4a |
| 43 | An authority of the bundle constrained to `*.office.example` certifies `login.other.example` | The connection fails; its tokens are rejected | IDN-2.4a |
| 44 | A bundle that holds a certificate that is not of an authority, or a private key | Accipiter does not start: `ACC_IDN_TRUST_BUNDLE_INVALID` | IDN-2.4a |
| 45 | An issuer whose address changes, with the same `id`, and a restart | Users keep their identity; tokens of the old address are rejected | IDN-2.4b |
| 46 | Plain HTTP on one computer and an issuer at `http://login.company.example` | Accipiter does not start: `HTTPS required` | IDN-2.4c |
| 47 | Plain HTTP on one computer and a discovery document whose `jwks_uri` is `http://192.0.2.1/keys` | Its keys are not fetched; its tokens are rejected | IDN-2.4c |
| 48 | Plain HTTP on one computer, where `localhost` resolves to an address that is not loopback | No connection; its tokens are rejected | IDN-2.4c |
| 49 | An issuer at `http://localhost:8445` and an HTTPS `identity.resource`, outside development mode | Accipiter does not start: `HTTPS required` | IDN-2.4, IDN-2.4c |
| 50 | `scopes_in_both_claims = true`, `scope` with `accipiter:discover` and the claim with four scopes | Only `accipiter:discover` | IDN-6.2a |
| 51 | The same, with `accipiter:admin` only in `scope`, and `accipiter:query` only in the claim | Neither is granted; no event | IDN-6.2a |
| 52 | The same, and a token without `scope` | No scope: every function answers 403 | IDN-6.2a, IDN-6.5 |
