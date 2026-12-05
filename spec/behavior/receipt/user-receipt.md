# Receipt: user level, signature and keys

## Purpose

The signed receipt every delivered result carries: what its user level contains, how it is
signed and how its keys are published, rotated and revoked. The auditor and operator levels and
the receipt functions are in `levels-and-functions.md`.

**Format.** The receipt is signed as a **JWS** (RFC 7515) with **Ed25519** (RFC 8037), over its
canonical form **RFC 8785**. It is the same family of formats access tokens and session tickets
use. Public keys are published as a **JWKS** (RFC 7517).

## Depends on

[`result-fingerprint.md`](result-fingerprint.md) (RCP-3), [`levels-and-functions.md`](levels-and-functions.md), [`../request-path.md`](../request-path.md) (REC-11.4), [`../session/tickets.md`](../session/tickets.md) (SES-2.3), [`../audit/chain-and-seals.md`](../audit/chain-and-seals.md) (AUD-7.2), [`../../contracts/receipt.md`](../../contracts/receipt.md).

Standards this folder relies on:

| Standard | For |
|---|---|
| RFC 7515, RFC 8037, RFC 7517 | Signature and publication of keys |
| RFC 8785 | Canonical form of the receipt |
| SHA-256 (FIPS 180-4) | Hashes |
| LtHash32 (Lewi et al., "Securing Update Propagation with Homomorphic Hashing", 2019; reference implementation in the Folly library) | Result fingerprint that does not depend on order |

## RCP-1 Principles

- **RCP-1.1.** Every delivered result carries a signed receipt: the immediate one, the streamed one, every result of a batch, the one collected from a job, every page and every exported file.
- **RCP-1.2.** An error or a rejection carries no receipt. It carries its `request_id`.
- **RCP-1.3.** The receipt MUST NOT contain, at any level: result values, tokens, tickets or credentials.
- **RCP-1.4.** The user-level receipt MUST NOT contain: the identity of who queried, their roles or attributes, the SQL, physical names of tables or columns, the origin of the columns, the access rules applied, or any other field of the Menura plan. It can be pasted into a report.
- **RCP-1.5.** Only the receipt component uses the private signing key.
- **RCP-1.6.** The identifier of the receipt is the `request_id` of the request that produced it.

## RCP-2 Content of the user level

- **RCP-2.1.** The user-level receipt contains (`contracts/receipt.md`): identifier; session; instants of computation and of delivery; model; data publication; `reference_time` and `time_zone`; trust status and its warnings; whether it came from the cache; freshness; repeat validity; meaning of each column; permissions notice; result fingerprint; link to the audit log; executor.
- **RCP-2.2.** **Instants.** `computed_at` is when the query ran in the data store; `delivered_at`, when this result was delivered. In a result from the cache they differ, and `cache = true`. `computed_at` is the instant the executor delivered the last batch of the result.
- **RCP-2.3.** **Data.** The `manifest_id` and a hash of the set of versions read (`data_versions_hash`) are stated. Versions table by table are not in the user level, because they would reveal which physical tables were read; they are in the auditor level.
- **RCP-2.4.** **Trust status.** One of three values:

| Value | Condition |
|---|---|
| `verifiable` | Every table read has a version, the data is up to date and the engine is the tested version |
| `verifiable_with_warnings` | All have a version, but at least one warning applies |
| `not_reproducible` | Some table read has no version (a live table) |

- **RCP-2.5.** **Warnings** (closed list): `data_stale` (for some table read with a declared target, `delivered_at − data_as_of` exceeds its `fresh`, or its `health.status` is not `healthy`; fields `freshness` and `health` of the manifest, MG-REQ-0259); `engine_untested_version` (engine outside the tested version, `executors/clickhouse.md`); `past_session` (session in the past); `live_tables` (some table without a version).
- **RCP-2.5a.** **Freshness.** `freshness` contains `published_at` and `data_as_of`: the oldest of the `data_as_of` values of the tables read, or null if any has none (`connect` and `live` tables). Accipiter computes the age with its clock; it does not query the data.
- **RCP-2.6.** **Meaning of the columns.** For each column: name, label and description. They come from the description of the model that user can already see (`describe`), not from the plan. The unit is included only if the model declares it in its `business` extension (Menura 1.3.0). With Menura 1.2.2 (0.3.0) no model can declare it, so no column of a receipt has a unit. `ai_context` is not included in the receipt.
- **RCP-2.7.** **Permissions notice.** Always the same fixed text, in every receipt: exactly `This result reflects your access permissions.`, as the example of `contracts/receipt.md` shows. It does not state whether a filter was applied or which.
- **RCP-2.8.** **Repeat validity.** The date until which the result can be repeated exactly: the lower of the `readable_until` of the manifest (MG-REQ-0255) and the end of the retention period of the audit log. Null if the status is `not_reproducible`.
- **RCP-2.9.** **Link to the audit log.** `chain_id`, sequence number and hash of the start record of the request.
- **RCP-2.10.** **Values in 0.3.0.** 0.3.0 reads one publication adopted at start-up, over live tables only, and RCP-2.3 to RCP-2.5a and RCP-2.8 enter later; until then the receipt carries: `manifest_id` of the adopted publication; `data_versions_hash` as `sha256:` and the hexadecimal SHA-256 of the RFC 8785 form of the list of the tables read, sorted, each as `{"table": <logical name>, "version": null}`; `confidence = "not_reproducible"`; `notices = ["live_tables"]`; `freshness` with the `published_at` of the manifest and `data_as_of = null`; `repeatable_until = null`; `session_id = null`.

## RCP-4 Signature and keys

- **RCP-4.1.** The receipt is delivered as a JWS in compact serialization, with `alg = "EdDSA"`, `typ = "accipiter-receipt+jws"` and `kid`. The signed payload is the RFC 8785 canonical form of the receipt.
- **RCP-4.2.** The key that signs receipts is used for nothing else (SES-2.3, AUD-7.2).
- **RCP-4.3.** Public keys, current and previous, are published as a JWKS at `/.well-known/accipiter-receipt-keys`, without requiring a token (IDN-1.1). Each key states from when and until when it signed and, if it was revoked, from when. A key is an RFC 8037 JWK (`kty = "OKP"`, `crv = "Ed25519"`, `x`) with `use = "sig"`, `alg = "EdDSA"`, `kid` equal to its RFC 7638 thumbprint in base64url, and the members `accipiter_signs_from` (RFC 3339, the first instant it signed, kept in the durable store), `accipiter_signs_until` (RFC 3339; absent for the current key) and `accipiter_revoked_from` (RFC 3339; absent unless revoked). Keys are listed by `accipiter_signs_from`, newest first. The history is kept in the durable place as one object per key, `receipt-keys/<kid>.json`, holding `kid`, `x` and `accipiter_signs_from`, written only if absent (OPS-2.3) the first time the key signs, before that first receipt is delivered; `accipiter_signs_until` of a key is the `accipiter_signs_from` of the next newer key, so no object is ever rewritten.
- **RCP-4.4.** A public key is never removed from that list.
- **RCP-4.5.** **Rotation.** When the key changes, the new one signs from that moment and the previous one remains only to verify.
- **RCP-4.6.** **Compromised key.** An administrator MAY mark a key as revoked from an instant. Verifying a receipt signed with it after that instant answers "not trustworthy".
- **RCP-4.7.** If the signing key is unavailable, Accipiter MUST NOT deliver results: the request fails with `ACC_RCP_SIGNING_UNAVAILABLE`.

## Fields, configuration and codes

```toml
[receipts]
signing_key = "secret:accipiter_receipt_key"   # RCP-4.2, OPS-4.1a
```

Verifying does not fail with an error when the receipt is false: it answers `valid = false` with
the reason.

| Code | Rule | Class |
|---|---|---|
| `ACC_RCP_SIGNING_UNAVAILABLE` | RCP-4.7 | `unavailable` |

## Test cases

| # | Case | Expected result | Rule |
|---|---|---|---|
| 1 | Computed against taken from the cache | Same fingerprint; different `cache` and instants | RCP-2.2, RCP-3.5 |
| 2 | A search for identity, SQL and physical names in the user level | None appears | RCP-1.4 |
| 3 | Two users with different access filters | The same permissions notice text | RCP-2.7 |
| 4 | A query over a live table | `not_reproducible`, warning `live_tables`, no validity | RCP-2.4, RCP-2.8 |
| 5 | Data late according to the manifest | `verifiable_with_warnings`, warning `data_stale` | RCP-2.5 |
| 6 | A receipt signed with a key already rotated | Still verifies | RCP-4.4, RCP-4.5 |
| 7 | A receipt later than the revocation of its key | "Not trustworthy" | RCP-4.6 |
| 8 | The signing key is unreachable | `ACC_RCP_SIGNING_UNAVAILABLE`; the result is not delivered | RCP-4.7 |
| 9 | A query error | No receipt, with `request_id` | RCP-1.2 |
