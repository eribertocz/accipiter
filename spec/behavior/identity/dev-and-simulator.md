# Identity: development mode and permission simulator

## Purpose

How to work without an identity provider on a developer machine, and how to see what Accipiter
would decide about an access token without running a query.

## Depends on

[`token-validation.md`](token-validation.md), [`scopes-and-claims.md`](scopes-and-claims.md).

## IDN-12 Development mode

- **IDN-12.1.** Development mode offers an internal test issuer, to work without an identity provider.
- **IDN-12.2.** It is turned on only with the explicit option `identity.dev_issuer = true`.
- **IDN-12.3.** Accipiter MUST NOT start if `identity.dev_issuer = true` and `environment = "production"`.
- **IDN-12.4.** With development mode on, Accipiter MUST listen only on the local interface (`localhost`) and MUST write a prominent warning at every start-up.
- **IDN-12.5.** The keys of the test issuer are generated at every start-up and are not stored.
- **IDN-12.6.** Tokens of the test issuer pass through the same IDN-3 rules as any other.
- **IDN-12.7.** **Token endpoint.** With development mode on, `POST /dev/token` issues a token of the test issuer, without requiring one. Its body is a JSON object with `subject` (mandatory), `scopes`, `roles` and `attributes` (optional) and `lifetime_seconds` (optional, at most 3600, 300 by default). It answers 200 with `access_token`, `token_type` (`Bearer`) and `expires_in`. Any other body answers 400 with `ACC_IDN_DEV_REQUEST_INVALID`. Without development mode, the path does not exist and answers like any unknown path (API-2.9).
- **IDN-12.8.** **The test issuer.** Its `id` is `dev` and its `issuer` is `accipiter-dev`; `user_type = "internal"`, `lane = "screen"`, `algorithms = ["EdDSA"]`, every scope of IDN-6.1 in `max_scopes`, `scope_claim = "scope"`, `roles_claim = "roles"`, and each attribute read from the claim of its own name. Its tokens carry `aud` equal to `identity.resource`, `iat`, `exp`, `jti` and `typ = at+jwt`.

## IDN-13 Permission simulator

- **IDN-13.1.** The command `accipiter identity explain --token-file <file>` shows, without running any query: the issuer recognized; the result of each check of IDN-3, with the exact code if it fails; the resulting identity; the effective scopes and those dropped by the ceiling; the roles and attributes obtained; and the security context Menura would receive.
- **IDN-13.2.** It is a local command, for whoever has access to the configuration. It does not exist as a function of any door.
- **IDN-13.3.** The command MUST NOT print the token or write it to any log.
- **IDN-13.4.** **Output.** One line per check of IDN-3, in order, `ok <check>` or `FAIL <check> <code>`, until the first failure. If every check passes, then `identity: ` followed by the canonical JSON (RFC 8785) of the identity of IDN-5.1, `dropped_scopes: ` with the scopes dropped by the ceiling, and `security_context: ` with the canonical JSON of `{subject, roles, attributes}` as Menura would receive them (IDN-7.6). Exit status 0 if the token is valid, 1 if not. `<check>` is one of `size`, `format`, `issuer`, `algorithm`, `key`, `signature`, `audience`, `validity`, `lifetime`, `subject`, `type`.

## Fields, configuration and codes

| Code | Rule | Class |
|---|---|---|
| `ACC_IDN_DEV_REQUEST_INVALID` | IDN-12.7 | `invalid_request` |

## Test cases

The cases of these rules are the attack catalog: [`attack-catalog.md`](attack-catalog.md).
