# Identity: immediate cut-off and sender-constrained tokens

## Purpose

Two protections an issuer may turn on: checking with the issuer that a token is still active,
and binding a token to the client that presents it.

## Depends on

[`token-validation.md`](token-validation.md), [`../../architecture/storage.md`](../../architecture/storage.md) (OPS-3).

## IDN-9 Immediate cut-off (optional, per issuer)

- **IDN-9.1.** If the issuer declares `introspection`, Accipiter MUST, in addition to IDN-3, call the introspection endpoint (RFC 7662) and reject the token if the response is not `active = true`.
- **IDN-9.2.** The result of the introspection MAY be kept in memory for a configurable time (`introspection.cache_seconds`; 0 by default, that is, not kept).
- **IDN-9.3.** If the introspection endpoint does not answer, the token MUST be rejected.
- **IDN-9.4.** Without `introspection`, a revoked access ends when the token expires. The documentation of the issuer MUST say so.

## IDN-10 Sender-constrained tokens (optional, per issuer)

- **IDN-10.1.** If the issuer declares `sender_constraint = "dpop"` or `"mtls"`, Accipiter MUST require and verify the corresponding proof (RFC 9449 or RFC 8705) and reject a token without the `cnf` claim or with an invalid proof.
- **IDN-10.2.** The default is `"none"`.
- **IDN-10.3.** **DPoP.** With `sender_constraint = "dpop"`, the token arrives with the scheme `Authorization: DPoP <token>` (not `Bearer`) together with the `DPoP` header carrying a new proof on every request. Accipiter MUST verify: the signature of the proof; that the thumbprint of its public key equals `cnf.jkt` of the token; that `htm` and `htu` are the method and the address of the request; that `ath` is the hash of the token; that `iat` is within the tolerance; and that `jti` was not used before within that window. If the issuer requires it, Accipiter handles the `DPoP-Nonce` value as RFC 9449 states. **[Verified: Keycloak documentation, DPoP officially supported since 26.4 with this scheme and the `cnf.jkt` claim, 2026-11-28]**
- **IDN-10.4.** **Doors.** DPoP is supported only in the API door. The MCP specification does not define it, and the ADBC Flight SQL driver sends the same header on every call, without generating a new proof per request. A DPoP-bound token presented at the MCP or SQL door is rejected (`ACC_IDN_SENDER_PROOF_INVALID`). An issuer with mandatory DPoP therefore serves only API clients.
- **IDN-10.5.** The list of `jti` values of proofs already used is per replica (OPS-3) and lasts the clock tolerance. **[Default]**
- **IDN-10.6.** mTLS (RFC 8705) is out of the MVP **[Default]**: it requires TLS to end at Accipiter and not behind other equipment.

## Fields, configuration and codes

| Code | Rule | Class the client sees |
|---|---|---|
| `ACC_IDN_TOKEN_INACTIVE` | IDN-9.1 | 401 `invalid_token` |
| `ACC_IDN_INTROSPECTION_UNAVAILABLE` | IDN-9.3 | 401 `invalid_token` |
| `ACC_IDN_SENDER_PROOF_INVALID` | IDN-10.1 | 401 `invalid_token` |

## Test cases

The cases of these rules are the attack catalog: [`attack-catalog.md`](attack-catalog.md).
