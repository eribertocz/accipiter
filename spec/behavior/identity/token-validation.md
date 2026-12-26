# Identity: access token validation

## Purpose

How Accipiter decides who is calling: which issuers it trusts, the checks an access token must
pass and their order, how issuer keys are obtained, and the identity that results.

## Depends on

[`scopes-and-claims.md`](scopes-and-claims.md), [`responses.md`](responses.md), [`optional.md`](optional.md), [`dev-and-simulator.md`](dev-and-simulator.md), [`../../engineering/standards.md`](../../engineering/standards.md) (ENG-4.2).

Standards this file relies on:

| Standard | For |
|---|---|
| OAuth 2.1 (IETF draft) and RFC 6750 | Use of the access token as a bearer token |
| RFC 7519 (JWT), RFC 7515 (JWS), RFC 7517 (JWK) | Format and signature of the token |
| RFC 8725 | Best practices for JWT validation |
| RFC 8414 and OpenID Connect Discovery 1.0 | Discovering the keys of the issuer |
| RFC 8707 | Audience: the token is for this service |
| RFC 9728 | Protected resource metadata |
| RFC 9068 | JWT profile for access tokens (`client_id`, `scope`) |
| RFC 8693 | Delegation (`act`) |
| RFC 7662 | Introspection (immediate cut-off, optional) |
| RFC 9449 (DPoP) and RFC 8705 (mTLS) | Tokens bound to their presenter (optional) |
| MCP 2026-07-28, authorization | Requirements of an MCP server as a resource server |

**[Verified: MCP 2026-07-28 authorization specification, 2026-11-28]** A protected MCP server:
MUST implement RFC 9728; MUST validate that the token was issued for it as audience (RFC 8707);
MUST answer 401 to an invalid or expired token; MUST NOT accept or forward other tokens; receives
the token in the `Authorization` header of every request and MUST NOT accept it in the query
string; SHOULD include `scope` and `resource_metadata` in the `WWW-Authenticate` header; SHOULD
answer 403 with `error="insufficient_scope"` when the scope is insufficient; SHOULD NOT advertise
`offline_access`. The base specification does not mention DPoP or mTLS.

## IDN-1 Principles

- **IDN-1.1.** Every request, through any door, MUST carry a valid access token. The only exceptions are, and the list is closed: (a) the protected resource metadata document; (b) the health checks `/healthz` and `/readyz`; (c) the public keys that sign receipts; (d) in development mode only, the token endpoint of the test issuer (IDN-12.7).
- **IDN-1.2.** Token validation MUST happen before any other stage. Before validating it, Accipiter MUST NOT compile, read the catalog, read the data store, or return any information about the model or the data.
- **IDN-1.3.** On any doubt or failure during validation, the request MUST be rejected. No internal failure of the identity component can result in an accepted request.
- **IDN-1.4.** Accipiter MUST NOT store passwords or manage users, and MUST NOT issue access tokens, except the test issuer of development mode (IDN-12): no route of any door and no command of the command line creates, changes or deletes a user or a password, or answers with an access token, outside development mode; and no configuration key holds a password except the secrets with which Accipiter authenticates itself to another service (OPS-4.1a).
- **IDN-1.5.** The token MUST arrive in the header `Authorization: Bearer <token>` (or `Authorization: DPoP <token>`, IDN-10.3); in Flight SQL, in the equivalent header of the call. Accipiter MUST NOT accept a token in the query string, in the body, or in a cookie. A request is rejected with `ACC_IDN_TOKEN_LOCATION` when it carries a query parameter `access_token`, a top-level member `access_token` in a JSON body, a field `access_token` in a form body (`application/x-www-form-urlencoded`), or a cookie named `access_token` (RFC 6750, sections 2.2 and 2.3). This check runs before the token of the header is validated and before every other check of the request except the brake (IDN-11.7), and it applies even when the header carries a valid token. The client receives what IDN-11.4 states for an invalid token. The check does not apply to the paths that require no token (IDN-1.1): there, an `access_token` query parameter is unknown (API-2.5) and a cookie is ignored. An `Authorization` header with another scheme (compared without regard to case, RFC 9110 section 11.1) carries no token (`ACC_IDN_TOKEN_MISSING`); a repeated `Authorization` header, or one that is not text, is an invalid token (`ACC_IDN_TOKEN_MALFORMED`) and counts for the brake (IDN-11.7).
- **IDN-1.6.** Accipiter MUST NOT use cookies for any purpose: it never sets one, and it reads none except to apply IDN-1.5.
- **IDN-1.7.** The token MUST NOT be written, whole or in a reversible form, to the audit log, the technical logs, the traces, the error messages or any store. To correlate, the value of the `jti` claim MAY be kept, if present.
- **IDN-1.8.** Accipiter MUST NOT forward the received token to any other service (data store, Mergus, another server). The one exception is the introspection endpoint of the issuer that issued it (IDN-9.5).

## IDN-2 Issuers

- **IDN-2.1.** Accipiter trusts only the issuers declared in its configuration. A token from an undeclared issuer MUST be rejected.
- **IDN-2.2.** Each issuer declares: its internal identifier (`id`), its issuer address (`issuer`), the user type (`user_type`: `internal`, `external` or `machine`), the default lane (`lane`), the scope ceiling (`max_scopes`), the allowed algorithms (`algorithms`), the expected audience if it differs from the general one (`expected_audience`), and its mapping table (IDN-7).
- **IDN-2.3.** The issuer of a token is chosen by comparing its `iss` claim with the `issuer` address of each declared issuer, by **exact string equality**, without normalizing case, trailing slashes, ports or encoding.
- **IDN-2.4.** The keys of an issuer are obtained from its discovery document (OpenID Connect Discovery or RFC 8414) or from a declared `jwks_uri` address. All those addresses MUST use HTTPS, except in development mode and as IDN-2.4c states.
- **IDN-2.4a.** **Authorities of the operator.** `identity.tls_trust_bundle` MAY name a file of one or more PEM certificates (`-----BEGIN CERTIFICATE-----`), each of a certificate authority (basic constraints with `cA` true). The HTTPS client that reaches the issuers (discovery, keys and introspection) then trusts the authorities of the platform and, in addition, those of the file. Every certificate check still applies in full, in every mode: chain, validity, the name of the address, and the name constraints of the authority, so an authority constrained to `*.office.example` certifies no other name. The file holds no secret and is read at start; a missing or unreadable file, or one that holds anything but certificates of authorities, stops the start with `ACC_IDN_TRUST_BUNDLE_INVALID`. Without the key, only the authorities of the platform are trusted.
- **IDN-2.4c.** **An issuer on the same computer.** With plain HTTP on one computer (API-2.2a), the addresses of an issuer (`issuer`, discovery, `jwks_uri` and `introspection.endpoint`) MAY use `http://` when their host is `localhost`, `127.0.0.1` or `[::1]`; any other host keeps HTTPS. A request to one of them connects only to a loopback address, whatever `localhost` resolves to, and never through a proxy. A discovery document whose `jwks_uri` breaks this rule is a failed fetch of the keys (IDN-4.2). Every check of the token stays the same.
- **IDN-2.4b.** **Moving an issuer.** Changing the `issuer` address of a declared issuer, its discovery or `jwks_uri` address, or `tls_trust_bundle`, is a configuration change that takes effect at the next start: no other state is migrated. A user keeps their identity as long as the issuer keeps its `id` (IDN-2.5), so an installation that moves its identity provider to another address, from one computer to several, keeps its users, their audit records and their receipts. Tokens issued under the old address no longer match (IDN-2.3).
- **IDN-2.5.** The identity of a user is the pair (issuer `id`, `sub`). The same `sub` in two different issuers is two different users.
- **IDN-2.6.** An issuer with `user_type = external` MUST NOT have in its `max_scopes` the scopes `accipiter:audit`, `accipiter:operate` or `accipiter:admin`. A configuration that tries is invalid, and Accipiter MUST NOT start with it.
- **IDN-2.7.** Two declared issuers MUST NOT share the same `issuer` address, nor the same `id`. Either is a configuration error.

## IDN-3 Token validation

The checks run **in this order**, and the first one that fails stops validation.

- **IDN-3.1.** **Size.** A token larger than 16 KiB **[Default]** MUST be rejected before it is parsed.
- **IDN-3.2.** **Format.** The token MUST be a signed JWT (JWS compact serialization, three parts). Any other format is rejected. Encrypted JWTs without a signature are not accepted. A header with `crit` is rejected: Accipiter understands no JWS extension (RFC 7515, section 4.1.11). A claim that IDN-3 to IDN-8 read, present with a JSON type other than the one its rule gives (for example a `scope` that is not a string, a roles claim that is not a list of strings, an `act` without a string `sub`, or a `client_id`, `azp`, `jti`, `exp`, `nbf` or `iat` of another type), makes the token malformed (`ACC_IDN_TOKEN_MALFORMED`).
- **IDN-3.3.** **Issuer.** `iss` is read without trusting it yet, only to choose the issuer (IDN-2.3). If it matches none, the token is rejected.
- **IDN-3.4.** **Algorithm.** The algorithm of the header (`alg`) MUST be in the `algorithms` list of the issuer. Accipiter MUST NOT accept `none` or symmetric algorithms (`HS256`, `HS384`, `HS512`), and MUST NOT allow them to be configured. Allowed list by default **[Default]**: `RS256`, `PS256`, `ES256`, `EdDSA`.
- **IDN-3.5.** **Key.** The key is looked up by `kid` among the keys of the chosen issuer. A key carried by the token itself (`jwk`, `jku`, `x5u`, `x5c`) is never used; those headers MUST be ignored. If the `kid` is not found, IDN-4.3 applies and, if it is still not found, the token is rejected.
- **IDN-3.6.** **Signature.** The signature MUST be verified with that key, and the key type MUST correspond to the algorithm. A key that declares `alg` MUST declare the algorithm of the header; otherwise the signature is invalid (RFC 7517, section 4.4).
- **IDN-3.7.** **Audience.** The `aud` claim MUST contain the resource identifier of this Accipiter (`resource`, IDN-11.2), which at the MCP door is its own (MCP-2.4b). If `aud` is a list, containing it is enough. If it is missing or does not contain it, the token is rejected.
- **IDN-3.8.** **Validity.** `exp` is mandatory; `now < exp + tolerance` MUST hold. If `nbf` is present, `now ≥ nbf − tolerance` MUST hold. If `iat` is present, `iat ≤ now + tolerance` MUST hold. The clock tolerance is configurable per issuer: 60 seconds by default and 300 at most **[Default]**. `exp`, `nbf` and `iat` are NumericDate values (RFC 7519): JSON numbers, with or without a fraction, compared at their exact value. A token without `exp` fails this check as expired (`ACC_IDN_TOKEN_EXPIRED`).
- **IDN-3.9.** **Maximum lifetime.** If `iat` is present and `exp − iat` exceeds the maximum lifetime accepted from the issuer (1 hour by default **[Default]**), the token MUST be rejected.
- **IDN-3.10.** **Subject.** `sub` is mandatory, of 1 to 200 characters. (Menura limits its `subject` to 256; room is reserved for the issuer prefix, IDN-7.6.)
- **IDN-3.11.** **Type.** If the issuer declares `require_at_jwt = true`, the `typ` header MUST be `at+jwt` or `application/at+jwt`, compared without regard to ASCII case (RFC 9068, section 4; RFC 7515, section 4.1.9). The default is `false`, so that an issuer that does not send it is accepted. The main defense against an identity token used as an access token is the audience (IDN-3.7).
- **IDN-3.12.** The "now" of these rules comes from the injected clock (ENG-4.2), in UTC.

## IDN-4 Issuer keys

- **IDN-4.1.** The keys of each issuer are kept in memory and refreshed according to the cache headers of its response, with a minimum of 5 minutes and a maximum of 24 hours **[Default]**. The cache header read is `Cache-Control: max-age`; a response without a usable `max-age` (missing, invalid, or with `no-store` or `no-cache`) counts as zero, so the minimum applies. `Expires` is not read.
- **IDN-4.2.** If a refresh fails, the stored keys stay in use while they do not exceed the maximum of IDN-4.1. Past that maximum without a successful refresh, every token of that issuer MUST be rejected. After a failed refresh, the next attempt for that issuer is made no sooner than 30 seconds later, the interval of IDN-4.3, whatever the traffic.
- **IDN-4.3.** On an unknown `kid`, Accipiter refreshes the keys of that issuer once before it decides, but it MUST NOT ask that issuer for its keys more than once every 30 seconds **[Default]**, whatever the number of tokens: within 30 seconds of the last request to it, a token with an unknown `kid` is rejected without a new request. A flood of tokens with false `kid` values therefore does not become a flood of requests to the issuer.
- **IDN-4.4.** Requests to the issuer have a maximum time of 5 seconds and a maximum response size of 1 MiB **[Default]**, and MUST NOT follow redirects to another server.
- **IDN-4.5.** Only keys whose declared use is signing (`use = sig`, or no `use`) and whose type is compatible with `algorithms` are accepted.
- **IDN-4.6.** **An exchange with an issuer holds only the requests that need it.** From 0.4.0, a request whose token can be validated without an exchange with an issuer (its keys are in memory and usable, IDN-4.1 and IDN-4.2, and no introspection is needed, IDN-9) is answered without waiting for any exchange in progress with any issuer: discovery, a refresh of keys (IDN-4.3) or an introspection, its own or another request's. A request that needs an exchange waits for it at most for the limits of IDN-4.4, and requests that need the same refresh of the same issuer wait for one exchange. The health checks (API-9) never wait for an issuer. So an issuer that is slow or does not answer delays only the requests that depend on it.

## IDN-5 The resulting identity

- **IDN-5.1.** A valid token yields an identity with these fields:

| Field | Content |
|---|---|
| `issuer_id` | Internal identifier of the issuer |
| `subject` | The `sub` of the token |
| `user_type` | `internal`, `external` or `machine` |
| `lane` | Default lane of the issuer (the limits rules may assign a more restrictive one) |
| `scopes` | Effective scopes (IDN-6.3) |
| `roles`, `attributes` | According to the mapping table (IDN-7) |
| `actor` | Who acts for the user, if any (IDN-8) |
| `token_id` | `jti`, if present |
| `expires_at` | `exp` |

- **IDN-5.2.** The identity is valid only for the request in which it was validated. Accipiter MUST NOT reuse an identity for another request without validating the token again. The result of verifying the signature of an identical token MAY be kept in memory until its `exp`, provided the immediate cut-off (IDN-9) is not active for that issuer.
- **IDN-5.3.** No other component of Accipiter reads the token. The other components receive only the identity.

## Fields, configuration and codes

```toml
environment = "production"            # "production" | "test" | "development"

[identity]
resource = "https://accipiter.company.example"   # canonical identifier (IDN-11.2)
resource_name = "Accipiter"                      # resource_name of the metadata (IDN-11.2)
dev_issuer = false                               # IDN-12
tls_trust_bundle = "/etc/accipiter/trust/office-ca.pem"   # optional (IDN-2.4a)

[[identity.issuers]]
id = "company"                        # at most 32 characters
issuer = "https://login.company.example/realms/internal"
user_type = "internal"                # internal | external | machine
lane = "screen"
advertise = true                      # listed in authorization_servers
algorithms = ["RS256", "ES256"]
max_scopes = ["accipiter:discover", "accipiter:query", "accipiter:background",
              "accipiter:export", "accipiter:audit", "accipiter:operate", "accipiter:admin"]
clock_tolerance_seconds = 60
max_token_lifetime_seconds = 3600
require_at_jwt = false
scope_claim = "scope"
scopes_in_both_claims = false            # true: only what is in `scope` and in `scope_claim` (IDN-6.2a)
roles_claim = "realm_access.roles"
roles_allow = ["zone_analyst", "management", "auditor"]
machine_clients = ["weekly-report"]
agent_clients = ["company-assistant"]       # their requests go to the lane agents (LIM-2.2a)
machine_claim = "preferred_username"        # IDN-8.3, with machine_claim_prefix
machine_claim_prefix = "service-account-"
sender_constraint = "none"            # none | dpop | mtls

[identity.issuers.roles_map]
"bi-analyst" = "zone_analyst"

[identity.issuers.attributes]
zone = "zone"                         # model attribute = claim path

[identity.issuers.introspection]      # optional (IDN-9)
client_id = "accipiter"
endpoint = "https://login.company.example/realms/internal/protocol/openid-connect/token/introspect"
client_secret = "secret:accipiter_introspection"
cache_seconds = 0

[[identity.issuers]]
id = "partners"
issuer = "https://login.company.example/realms/partners"
user_type = "external"
lane = "external"
advertise = false
algorithms = ["RS256"]
max_scopes = ["accipiter:discover", "accipiter:query"]
jwks_uri = "https://login.company.example/realms/partners/protocol/openid-connect/certs"   # instead of discovery (IDN-2.4)
expected_audience = "https://accipiter.partners.company.example"   # if it differs from identity.resource (IDN-2.2)
allow_external_machines = false       # IDN-8.3
```

An unknown key or an invalid value prevents start-up, with an error that names the key.

Exact codes, for the audit log and the simulator. The client receives only the class.

| Code | Rule | Class the client sees |
|---|---|---|
| `ACC_IDN_TOKEN_MISSING` | IDN-1.1 | 401, without `error` |
| `ACC_IDN_TRUST_BUNDLE_INVALID` | IDN-2.4a | Does not start |
| `ACC_IDN_TOKEN_LOCATION` | IDN-1.5 | 401 `invalid_token` |
| `ACC_IDN_TOKEN_TOO_LARGE` | IDN-3.1 | 401 `invalid_token` |
| `ACC_IDN_TOKEN_MALFORMED` | IDN-3.2 | 401 `invalid_token` |
| `ACC_IDN_ISSUER_UNKNOWN` | IDN-3.3 | 401 `invalid_token` |
| `ACC_IDN_ALGORITHM_NOT_ALLOWED` | IDN-3.4 | 401 `invalid_token` |
| `ACC_IDN_KEY_UNKNOWN` | IDN-3.5 | 401 `invalid_token` |
| `ACC_IDN_SIGNATURE_INVALID` | IDN-3.6 | 401 `invalid_token` |
| `ACC_IDN_AUDIENCE_MISMATCH` | IDN-3.7 | 401 `invalid_token` |
| `ACC_IDN_TOKEN_EXPIRED` | IDN-3.8 | 401 `invalid_token` |
| `ACC_IDN_TOKEN_NOT_YET_VALID` | IDN-3.8 | 401 `invalid_token` |
| `ACC_IDN_TOKEN_LIFETIME_TOO_LONG` | IDN-3.9 | 401 `invalid_token` |
| `ACC_IDN_SUBJECT_INVALID` | IDN-3.10 | 401 `invalid_token` |
| `ACC_IDN_TOKEN_TYPE` | IDN-3.11 | 401 `invalid_token` |
| `ACC_IDN_KEYS_UNAVAILABLE` | IDN-4.2 | 401 `invalid_token` |

## Test cases

The cases of these rules are the attack catalog: [`attack-catalog.md`](attack-catalog.md).

