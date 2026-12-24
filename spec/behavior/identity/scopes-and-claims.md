# Identity: scopes, roles, attributes and actor

## Purpose

What a validated access token allows: the service scopes, the roles and attributes handed to
Menura as its security context, and who acts for the user.

## Depends on

[`token-validation.md`](token-validation.md), [`responses.md`](responses.md) (IDN-11.5).

## IDN-6 Scopes (service permissions)

- **IDN-6.1.** The scopes are:

| Scope | Allows |
|---|---|
| `accipiter:discover` | Catalog, search, values of a field, freshness, capabilities, news of the model |
| `accipiter:query` | Query, batch, check and estimate, pages, sessions, status and cancellation of one's own requests, one's own receipt |
| `accipiter:background` | Background queries |
| `accipiter:export` | Export to a file |
| `accipiter:audit` | Full receipt, reading the audit log, repeating queries |
| `accipiter:operate` | Technical detail, seeing and cancelling requests of others, alarms |
| `accipiter:admin` | Activating a model, rollback, rehearsal, warm plan, cache purge, maintenance |

- **IDN-6.2.** Scopes are read from the `scope` claim (a space-separated string, RFC 9068). An issuer MAY declare another source claim (`scope_claim`).
- **IDN-6.2a.** **Only what is in both claims.** With `scopes_in_both_claims = true` in an issuer (`false` by default), the scopes of a token are those that are both in `scope` and in the claim `scope_claim` names: what was asked for the token, and what its person may have. The ceiling of IDN-6.3 applies to them. A token without one of the two claims has no scope. A scope that is in only one of them is not granted and records nothing. The setting needs a `scope_claim` other than `scope`: without it, the configuration problem is `required` on `scope_claim`.
- **IDN-6.3.** The effective scopes are the **intersection** of those of the token and the `max_scopes` of the issuer. If the token carries a scope above that ceiling, it is dropped and a security event `ACC_IDN_SCOPE_ABOVE_CEILING` is recorded, one per distinct dropped scope, without the text of the scope (IDN-1.7); a scope that is not a scope of the service (such as `openid`) is above every ceiling; the request continues with the effective scopes.
- **IDN-6.4.** There is no hierarchy among scopes: none implies another. `accipiter:admin` does not include `accipiter:query`.
- **IDN-6.5.** Without effective scopes, every function answers insufficient scope. There is no default permission.
- **IDN-6.6.** Each function declares the scope it requires. If it is missing, the response is that of IDN-11.5.
- **IDN-6.7.** The MCP door MUST NOT offer any function that requires `accipiter:audit`, `accipiter:operate` or `accipiter:admin`, even if the token carries them.

## IDN-7 Roles and attributes (Menura security context)

- **IDN-7.1.** Each issuer declares its mapping table:
  - `roles_claim`: path of the claim that holds the roles (for example `realm_access.roles` or `groups`);
  - `roles_map` (optional): equivalence between the name of a role in the token and its name in the model;
  - `roles_allow` (optional): closed list of roles accepted from that issuer;
  - `attributes`: for each attribute of the model, the path of the claim it comes from.
- **IDN-7.2.** Roles and attributes come **only** from the claims of the validated token. Accipiter MUST NOT take any role or attribute from the body of the request, its headers or its parameters.
- **IDN-7.3.** A role that is not in `roles_allow` (when the list exists) is dropped silently.
- **IDN-7.4.** Attribute values are passed to Menura unconverted. Menura validates their type against the declaration of the model; a type error (`ESEC-01`) or a missing required attribute (`ESEC-02`) is returned with the Menura code.
- **IDN-7.5.** Accipiter MUST NOT invent a default value for a missing attribute.
- **IDN-7.6.** The `subject` handed to Menura is `<issuer_id>:<sub>`. The `id` of an issuer has at most 32 characters, so the total never exceeds the 256 of Menura.
- **IDN-7.7.** Accipiter loads the model with `grant_authenticated_to_all = false`, always. It is not configurable.
- **IDN-7.8.** The security context is built on every request. It is not kept between requests.

## IDN-8 Who acts for the user

- **IDN-8.1.** The actor is the client program that presented the token. It is obtained, in this order: from the `act` claim (RFC 8693) if present; otherwise from `client_id` (RFC 9068); otherwise from `azp`. If none is present, the actor is empty.
- **IDN-8.2.** The actor is passed to Menura in the compile option `actor` and written to the audit log. The actor MUST NOT influence authorization, the limits of visible rows or the cache key.
- **IDN-8.3.** A token of an `internal` or `external` issuer MUST represent a person. If the issuer declares `machine_clients` (a list of `client_id` values), a token whose `client_id` is in that list is treated as `user_type = machine`. A token whose `sub` equals its `client_id` is a token of a machine (the client credentials grant, RFC 9068, section 2.2); so is a token whose claim named by the issuer's `machine_claim` begins with its `machine_claim_prefix`, for providers that do not follow RFC 9068 here (Keycloak marks service accounts with `preferred_username` beginning with `service-account-`). If such a token's `client_id` is not in `machine_clients`, it is rejected with `ACC_IDN_MACHINE_NOT_ALLOWED`. `machine_claim` and `machine_claim_prefix` are declared together or not at all; one without the other is `required` (ADM-2.9) on the missing key. In an `external` issuer, `machine_clients` MUST NOT be declared, except with `allow_external_machines = true`.
- **IDN-8.4.** A machine has its own roles and attributes, through the same mapping table. It inherits those of no person.
- **IDN-8.5.** **Agent identity managed by the company.** Accipiter does nothing special: the exchange happens between the client, the identity provider and the authorization server. Accipiter validates the resulting token like any other and records the actor. **[Verified: MCP extension, 2026-11-25]**

## Fields, configuration and codes

| Code | Rule | Class the client sees |
|---|---|---|
| `ACC_IDN_MACHINE_NOT_ALLOWED` | IDN-8.3 | 401 `invalid_token` |
| `ACC_IDN_SCOPE_INSUFFICIENT` | IDN-6.6 | 403 `insufficient_scope` |
| `ACC_IDN_SCOPE_ABOVE_CEILING` | IDN-6.3 | None: it is an event, and the request continues |

## Test cases

The cases of these rules are the attack catalog: [`attack-catalog.md`](attack-catalog.md).

## Open verification

- IDN-8.3: verified against the reference providers (#74): Ory Hydra 2.3.0 marks a client credentials token with `sub` equal to `client_id`; Keycloak 26.4.7 does not, and needs `machine_claim = "preferred_username"` with `machine_claim_prefix = "service-account-"`.
