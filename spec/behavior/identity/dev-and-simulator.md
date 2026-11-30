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
- **IDN-12.4.** With development mode on, Accipiter MUST listen only on the local interface (`localhost`) and MUST write a prominent warning at every start-up. The warning is one line on standard error at every start: `WARNING: development mode: the test issuer accepts tokens from POST /dev/token; never use it in production`. A `doors.api.listen` that is not a loopback address is a configuration problem (ADM-2.11). In development mode `doors.api.tls.mode` is not required and the door listens unencrypted on the loopback interface; `identity.resource` stays an HTTPS identifier.
- **IDN-12.5.** The keys of the test issuer are generated at every start-up and are not stored.
- **IDN-12.6.** Tokens of the test issuer pass through the same IDN-3 rules as any other.
- **IDN-12.7.** **Token endpoint.** With development mode on, `POST /dev/token` issues a token of the test issuer, without requiring one. Its body is a JSON object with `subject` (mandatory), `scopes`, `roles` and `attributes` (optional) and `lifetime_seconds` (optional, at most 3600, 300 by default). It answers 200 with `access_token`, `token_type` (`Bearer`) and `expires_in`. Any other body answers 400 with `ACC_IDN_DEV_REQUEST_INVALID`. Without development mode, the path does not exist and answers like any unknown path (API-2.9). The body follows API-2.8: `subject` is a string of 1 to 200 characters; `scopes` a list of strings, any of which is accepted (the ceiling drops the rest, IDN-6.3); `roles` a list of strings; `attributes` an object of any JSON values; `lifetime_seconds` an integer from 1 to 3600. An unknown member or any other type or value is 400. The 400 is the RFC 9457 problem document of `ACC_IDN_DEV_REQUEST_INVALID` (ERR-3.1), also written as an IDN-11.9 line with `issuer=dev`. The 200 is `application/json` in canonical JSON with exactly `access_token`, `token_type` and `expires_in`.
- **IDN-12.8.** **The test issuer.** Its `id` is `dev` and its `issuer` is `accipiter-dev`; `user_type = "internal"`, `lane = "screen"`, `algorithms = ["EdDSA"]`, every scope of IDN-6.1 in `max_scopes`, `scope_claim = "scope"`, `roles_claim = "roles"`, and each attribute read from the claim of its own name. Its tokens carry `aud` equal to `identity.resource`, `iat`, `exp`, `jti` and `typ = at+jwt`. Each token carries `kid = "dev"`, `iss = "accipiter-dev"`, a `jti` that is a UUID version 4 from the randomness port, `scope` as the space-joined `scopes`, `roles` as a list, and each member of `attributes` as a top-level claim of the same name; the test issuer maps every top-level claim that is not registered (`iss`, `sub`, `aud`, `exp`, `iat`, `nbf`, `jti`, `scope`, `roles`, `client_id`, `azp`, `act`, `cnf`) to an attribute of the same name. A declared issuer with `id = "dev"` or `issuer = "accipiter-dev"` while development mode is on is `issuer identifier declared twice` or `issuer address declared twice` (IDN-2.7). The test issuer is not advertised (`advertise = false`, IDN-11.2). A member of `attributes` named like a registered claim is 400.

## IDN-13 Permission simulator

- **IDN-13.1.** The command `accipiter identity explain --token-file <file>` shows, without running any query: the issuer recognized; the result of each check of IDN-3, with the exact code if it fails; the resulting identity; the effective scopes and those dropped by the ceiling; the roles and attributes obtained; and the security context Menura would receive.
- **IDN-13.2.** It is a local command, for whoever has access to the configuration. It does not exist as a function of any door.
- **IDN-13.3.** The command MUST NOT print the token or write it to any log.
- **IDN-13.4.** **Output.** One line per check of IDN-3, in order, `ok <check>` or `FAIL <check> <code>`, until the first failure. If every check passes, then `identity: ` followed by the canonical JSON (RFC 8785) of the identity of IDN-5.1, `dropped_scopes: ` with the scopes dropped by the ceiling, and `security_context: ` with the canonical JSON of `{subject, roles, attributes}` as Menura would receive them (IDN-7.6). Exit status 0 if the token is valid, 1 if not. `<check>` is one of `size`, `format`, `issuer`, `algorithm`, `key`, `signature`, `audience`, `validity`, `lifetime`, `subject`, `type`, `machine` (IDN-8.3), `sender` (IDN-10). Keys unavailable are reported as `key`, not yet valid as `validity`; the simulator validates as a door without DPoP (IDN-10.4), so a DPoP-bound token prints `FAIL sender ACC_IDN_SENDER_PROOF_INVALID`. `identity: ` is the canonical JSON of the fields of IDN-5.1, with `expires_at` in RFC 3339 UTC and `actor` and `token_id` as `null` when absent; `dropped_scopes: ` is the canonical JSON list of the dropped scopes of the service in token order, with one `"<foreign>"` per dropped scope that is not of the service (IDN-1.7); `security_context: ` is as IDN-7.6 states. An invalid configuration prints the report of ADM-2.11 and exits 1; a token file that cannot be read prints `token file cannot be read` and exits 1; one final line break of the file is removed, nothing else; usage errors name `identity explain` (ADM-2.13). A token file that is not UTF-8 counts as unreadable. The keys of the test issuer live only in a running `serve` (IDN-12.5), so `explain` has no key for it and reports such a token as `FAIL key ACC_IDN_KEYS_UNAVAILABLE`.

## Fields, configuration and codes

| Code | Rule | Class |
|---|---|---|
| `ACC_IDN_DEV_REQUEST_INVALID` | IDN-12.7 | `invalid_request` |

## Test cases

The cases of these rules are the attack catalog: [`attack-catalog.md`](attack-catalog.md).
