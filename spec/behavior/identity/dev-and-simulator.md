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

## IDN-13 Permission simulator

- **IDN-13.1.** The command `accipiter identity explain --token-file <file>` shows, without running any query: the issuer recognized; the result of each check of IDN-3, with the exact code if it fails; the resulting identity; the effective scopes and those dropped by the ceiling; the roles and attributes obtained; and the security context Menura would receive.
- **IDN-13.2.** It is a local command, for whoever has access to the configuration. It does not exist as a function of any door.
- **IDN-13.3.** The command MUST NOT print the token or write it to any log.

## Test cases

The cases of these rules are the attack catalog: [`attack-catalog.md`](attack-catalog.md).
