# Audit log: encryption, chain and seals

## Purpose

How the sealed part of a record is encrypted, how records are chained so that any alteration is
detected, and how signed seals stored elsewhere protect the chain against being rewritten whole.

## Depends on

[`records.md`](records.md) (AUD-1.2), [`reading-and-expiry.md`](reading-and-expiry.md) (AUD-8.3), [`../admin/repeat.md`](../admin/repeat.md), [`../../architecture/storage.md`](../../architecture/storage.md), [`../../contracts/audit-seal.md`](../../contracts/audit-seal.md).

## AUD-5 Encryption of the sealed part

- **AUD-5.1.** The sealed part of each record is encrypted with authenticated encryption (AES-256-GCM **[Default]**), with a data key of the **period** the record belongs to. A period is one day in UTC **[Default]**.
- **AUD-5.2.** Period keys are kept in the secrets store, encrypted with a master key used for nothing else. The key that signs receipts, the ticket key and the cache key MUST NOT be reused.
- **AUD-5.3.** Only the repeat function (`admin/repeat.md`) decrypts the sealed part. No function that reads the audit log returns it.
- **AUD-5.4.** The hash of the record (AUD-6) covers the ciphertext, not the clear text. The chain can therefore be verified without keys, and stays verifiable when the key is destroyed.

## AUD-6 Chain

- **AUD-6.1.** Each replica of Accipiter writes its own chain, identified by `chain_id`. Within a chain, each record carries a consecutive sequence number, starting at 1.
- **AUD-6.2.** The hash of a record is the SHA-256 of its canonical form (RFC 8785), without the field `hash`. Each record includes `prev_hash`: the hash of the previous one in its chain. The first carries a null `prev_hash` and records the start-up of the replica.
- **AUD-6.3.** Records are committed in groups: Accipiter MAY accumulate them for up to 5 milliseconds **[Default]** before writing them together. A request waits for the confirmation of its group.
- **AUD-6.4.** On an orderly shutdown, a replica closes its chain with a final record. A chain without a final record ended abruptly, and verification reports it.

## AUD-7 Seals

- **AUD-7.1.** Every 60 seconds **[Default]**, and on shutdown, a seal is issued: a signed document that contains, for each chain with new records, its `chain_id`, the last sequence number and its hash; plus the instant, the seal number and the hash of the previous seal.
- **AUD-7.2.** The seal is signed with a key used for nothing else (Ed25519).
- **AUD-7.3.** Seals are stored in a place **different** from the store of the audit log, with different credentials. The credentials of Accipiter over that place allow adding and reading, not modifying or deleting.
- **AUD-7.4.** If the seals place is unavailable, Accipiter keeps serving, records an alarm and retries. If more than 1 hour **[Default]** passes without being able to seal, AUD-1.2 applies.
- **AUD-7.5.** If the deployment declares a timestamp authority (RFC 3161), each seal MAY also carry its timestamp. **[To verify]**
- **AUD-7.6.** With several replicas, only one issues the seal in each interval. How it is chosen is an internal detail; a duplicate seal is not an error.

## Fields, configuration and codes

```toml
[audit]
retention_days = 1825                 # mandatory, no default value
group_commit_ms = 5
seal_interval_seconds = 60
seal_max_delay_seconds = 3600
sealed_key = "secret:accipiter_audit_master_key"
seal_signing_key = "secret:accipiter_audit_seal_key"

[audit.store]                         # takes no key: the audit log lives in [storage.durable] (OPS-2.1)
[audit.seal_store]                    # takes no key: the seals live in [storage.seals] (OPS-2.1)

[audit.forward]                       # optional (AUD-8.6)
```

| Code | Rule | Class |
|---|---|---|
| `ACC_AUD_SEAL_DELAYED` | AUD-7.4 | Alarm; afterwards, `unavailable` |

## Test cases

| # | Case | Expected result | Rule |
|---|---|---|---|
| 1 | Reading the audit log with `accipiter:audit` | Does not return the sealed part | AUD-5.3 |
| 2 | The whole chain is rewritten from one point, with consistent hashes | Verification detects it through the seals | AUD-7.3, AUD-8.3 |
| 3 | A replica killed | The chain has no final record and verification reports it | AUD-6.4 |
| 4 | Two replicas at once | Two chains; one seal covers both | AUD-6.1, AUD-7.1 |
| 5 | The seals place down for 10 minutes | Serving continues, with an alarm | AUD-7.4 |
| 6 | The seals place down for more than 1 hour | Accipiter stops serving | AUD-7.4 |
| 7 | One hundred simultaneous requests | All confirmed; overhead within the performance target | AUD-6.3 |

## Open verification

- AUD-7.5: an RFC 3161 library that meets the dependency rule (TEC-2.1).
