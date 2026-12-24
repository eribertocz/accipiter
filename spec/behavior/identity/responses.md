# Identity: responses and metadata

## Purpose

What a caller receives when it presents no access token, an invalid one, or one without the
required scope; and the metadata document that tells a client where to obtain a token.

## Depends on

[`token-validation.md`](token-validation.md), [`scopes-and-claims.md`](scopes-and-claims.md), [`../../architecture/storage.md`](../../architecture/storage.md) (OPS-3.1), [`../../doors/mcp.md`](../../doors/mcp.md), [`../../doors/sql.md`](../../doors/sql.md).

## IDN-11 Responses and metadata

- **IDN-11.1.** Accipiter publishes its protected resource metadata (RFC 9728) at `/.well-known/oauth-protected-resource`, without requiring a token.
- **IDN-11.2.** The document contains: `resource` (the canonical identifier of this Accipiter: an HTTPS address, or the address of API-2.2a, with no fragment and no trailing slash), `authorization_servers` (the `issuer` addresses of the issuers with `advertise = true`), `scopes_supported` (`accipiter:discover` and `accipiter:query`), `bearer_methods_supported` (`["header"]`) and `resource_name` (`identity.resource_name`, `Accipiter` when it is not configured). The document is served at the address RFC 9728, section 3.1, derives from `resource`: the well-known path `/.well-known/oauth-protected-resource` followed by the path of `resource`, if it has one; `resource_metadata` in `WWW-Authenticate` is that address. It MUST NOT contain `offline_access`.
- **IDN-11.3.** **No token.** Response 401 with `WWW-Authenticate: Bearer resource_metadata="<address>", scope="<scopes of the function>"`. The scopes are separated by one space, in the order of `x-accipiter-scopes` in the API description. When the function requires no scope, or the path is unknown (API-2.9), the `scope` parameter is left out.
- **IDN-11.4.** **Invalid token.** Response 401 with `WWW-Authenticate: Bearer error="invalid_token", resource_metadata="<address>"`. The response to the client MUST NOT reveal **which** check failed: neither the body nor `error_description` distinguishes signature, issuer, audience or validity. The exact code is written only to the audit log. The error document the client receives carries the code `ACC_IDN_TOKEN_INVALID` for every invalid-token rejection, and `ACC_IDN_TOKEN_MISSING` when there is no token.
- **IDN-11.5.** **Insufficient scope.** Response 403 with `WWW-Authenticate: Bearer error="insufficient_scope", scope="<every scope the function requires>", resource_metadata="<address>"`.
- **IDN-11.6.** In MCP and in Flight SQL the equivalent error of the protocol is returned, with the same information and the same restrictions (`doors/mcp.md`, `doors/sql.md`).
- **IDN-11.7.** **Brake on failed attempts.** The network origin is the address of the connection; with `doors.api.tls.mode = "upstream"` and `forwarded_for_header` set, it is the last address of that header (API-2.10). From 0.4.0 the origin of an IPv6 address is its /64 prefix, so that addresses of one network count together; the origin of an IPv4 address is the address, and an IPv4-mapped IPv6 address (`::ffff:0:0/96`) counts as the IPv4 address it carries. The brake keeps at most 65,536 origins per replica **[Default]**; when it holds that many and a new origin fails, the origin whose most recent counted failure is the oldest is forgotten first. If one network origin exceeds 20 invalid tokens per minute on a replica **[Default; counted per replica, OPS-3.1]**, its following requests receive 429 with `Retry-After`, without the token being validated, for the waiting time. The window slides over the last 60 seconds: when an origin already has 20 invalid tokens in it, its next request receives 429, so the 21st attempt is braked. Every rejection that answers `invalid_token` counts, `ACC_IDN_TOKEN_LOCATION` included; a missing token, an insufficient scope and a braked request do not. Every path that requires a token is braked; the paths of IDN-1.1 that require none never are. The response carries the problem body of `ACC_IDN_TOO_MANY_FAILURES` with `retry_after_seconds` equal to `Retry-After`: the seconds, rounded up, until the oldest counted failure leaves the window. It carries no `WWW-Authenticate`. The brake is the first check of a request. The event `ACC_IDN_TOO_MANY_FAILURES` is recorded.
- **IDN-11.8.** Every request rejected by identity MUST be recorded in the audit log with its exact code, the `issuer_id` if it was determined, and without the token.
- **IDN-11.9.** **Before the audit log exists (0.2.0).** Every rejection by identity and every identity event is written to standard error as one line `<code> issuer=<issuer_id or -> request_id=<request_id>`. The line holds nothing else: no token, no claim value. For a rejected token the issuer is `-`, because the issuer of an untrusted token is not reported; it is given for an insufficient scope and for identity events. From 0.3.0 IDN-11.8 replaces this rule.

## Fields, configuration and codes

| Code | Rule | Class the client sees |
|---|---|---|
| `ACC_IDN_TOO_MANY_FAILURES` | IDN-11.7 | 429 |
| `ACC_IDN_TOKEN_INVALID` | IDN-11.4 | 401 `invalid_token`: the only code the client receives for an invalid token |

## Test cases

The cases of these rules are the attack catalog: [`attack-catalog.md`](attack-catalog.md).
