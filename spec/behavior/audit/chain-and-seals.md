# Audit log: encryption, chain and seals

## Purpose

How the sealed part of a record is encrypted, how records are chained so that any alteration is
detected, and how signed seals stored elsewhere protect the chain against being rewritten whole.

## Depends on

[`records.md`](records.md) (AUD-1.2), [`reading-and-expiry.md`](reading-and-expiry.md) (AUD-8.3), [`../admin/repeat.md`](../admin/repeat.md), [`../../architecture/storage.md`](../../architecture/storage.md), [`../../contracts/audit-seal.md`](../../contracts/audit-seal.md).

## AUD-5 Encryption of the sealed part

- **AUD-5.1.** The sealed part of each record is encrypted with authenticated encryption (AES-256-GCM **[Default]**), with a data key of the **period** the record belongs to. A period is one day in UTC **[Default]**.
- **AUD-5.2.** Period keys are kept in the durable place, encrypted with a master key used for nothing else (AUD-5.2a). The key that signs receipts, the ticket key and the cache key MUST NOT be reused.
- **AUD-5.2a.** **Keys and their form.** The master key is the secret `audit.sealed_key`: exactly 32 bytes; any other length stops the start with `ACC_OPS_SECRET_INVALID`. A period key is 32 bytes drawn from the randomness of `ports` (ENG-4.2) when the first record of its period is written. It is stored in the durable place at `audit-keys/<period>.json`, where `<period>` is the UTC day `YYYY-MM-DD`, as the RFC 8785 canonical form of `{"period", "nonce", "wrapped"}`: `wrapped` is the AES-256-GCM encryption of the period key with the master key, a 12-byte random `nonce` and, as associated data, the bytes of `accipiter.audit_period_key:<period>`; `nonce` and `wrapped` are in standard base64. It is written "only if absent" (OPS-2.3): a replica that finds it already written reads and unwraps that one, so every replica uses the same key for a period. A key that cannot be read or unwrapped makes the records of its period fail like an unavailable store (AUD-1.2, `ACC_AUD_UNAVAILABLE`). Period keys are held in memory only while their period can receive records and never appear in a log, a trace or an error (ENG-3.10).
- **AUD-5.2b.** **The sealed part.** The `sealed` member of a record is `{"period", "nonce", "ciphertext"}` (`contracts/audit-record.md`): `ciphertext` is the AES-256-GCM encryption, with the period key and a 12-byte random `nonce`, of the RFC 8785 canonical form of `{"request": ..., "security_context": ...}` (AUD-3.2), with the bytes of `<chain_id>:<seq>` of the record as associated data, so a sealed part cannot be moved to another record; `nonce` and `ciphertext` are in standard base64. `period` is the UTC day of the record's `time`. A record that has nothing to seal has no `sealed` member.
- **AUD-5.3.** Only the repeat function (`admin/repeat.md`), the regeneration of the auditor and operator levels of a receipt (RCP-5.2a) and the comparison of two requests (RCP-6.7a) decrypt the sealed part. None of them returns it, and no function that reads the audit log returns it.
- **AUD-5.4.** The hash of the record (AUD-6) covers the ciphertext, not the clear text. The chain can therefore be verified without keys, and stays verifiable when the key is destroyed.

## AUD-6 Chain

- **AUD-6.1.** Each replica of Accipiter writes its own chain, identified by `chain_id`. Within a chain, each record carries a consecutive sequence number, starting at 1.
- **AUD-6.2.** The hash of a record is the SHA-256 of its canonical form (RFC 8785), without the field `hash`. Each record includes `prev_hash`: the hash of the previous one in its chain. The first carries a null `prev_hash` and records the start-up of the replica.
- **AUD-6.3.** **Group commit.** The records of a chain are written in groups, one group in flight at a time. While a group is being written, new records wait in the next group; that group is written as soon as the write before it ends, or `audit.group_commit_ms` (5 **[Default]**, from 0 to 100) after its first record if no write is in flight, and it holds at most `audit.group_max_records` records (256 **[Default]**, from 1 to 4096; more wait for the group after). Positions and hashes are given in the order the records join the group, so a group never splits a record and the chain of AUD-6.2 is unchanged. A record is confirmed when the store confirms its group (AUD-1.1). With a store that counts its writes, `n` records submitted at once to a chain with no write in flight are written in at most `ceil(n / group_max_records)` writes, and with one write in flight in at most one more; no write holds more than `group_max_records` records: never one write per record.
- **AUD-6.5.** **Object of a group.** A group is one object of the durable place, `audit/<chain_id>/<seq>.json`, where `<seq>` is the sequence number of its first record, written as 20 decimal digits with leading zeros. Its content is the RFC 8785 canonical form of a JSON array of the records of the group, in order of their sequence numbers, and it is written only if absent (OPS-2.3). A group never overlaps another: its first number is one more than the last number of the group before it. An object whose content is not such an array does not read as a group, and its chain does not verify; so it is, from 0.10.0, with the objects of a single record that 0.4.0 and earlier wrote (RDM-9.1). If a write is not confirmed, no record of its group is confirmed and the next group starts at the same position; if that position already holds a group of an earlier attempt of the same chain, the chain continues after it, as for one record (AUD-3.5).
- **AUD-6.6.** **Longest wait.** A request waits for the confirmation of its record at most `audit.confirm_timeout_ms` (2000 **[Default]**, from 100 to 30000) from the moment the record joins a group. Past it, the request is answered `ACC_AUD_UNAVAILABLE` and no data leaves (AUD-1.1); the write in flight still ends, and its group is confirmed or not as AUD-6.5 states. A slow store therefore delays requests by at most that time, and never makes one wait on the records of another for longer.
- **AUD-6.4.** On an orderly shutdown, a replica closes its chain with a final record. A chain without a final record ended abruptly, and verification reports it.

## AUD-7 Seals

- **AUD-7.1.** Every 60 seconds **[Default]**, and on shutdown, a seal is issued: a signed document that contains, for each chain with new records, its `chain_id`, the last sequence number and its hash; plus the instant, the seal number and the hash of the previous seal.
- **AUD-7.1a.** **Form of a seal.** A seal is one object of the seals place, `seals/<seal number>.json`, where the seal number is written as 20 decimal digits with leading zeros, as are the time stamps beside it (AUD-7.5). Its content is the RFC 8785 canonical form of an `accipiter.audit_seal` document (`contracts/audit-seal.md`), written only if absent (OPS-2.3). `chains` lists the chains in ascending order of `chain_id`. `signature` is the Ed25519 signature, in standard base64 (RFC 4648, section 4), over the RFC 8785 canonical form of the document without `signature`. `kid` is `sha256:` followed by the 64 lower-case hexadecimal digits of the SHA-256 of the 32 bytes of the public key. `prev_seal_hash` is `sha256:` and the SHA-256 of the stored bytes of the previous seal, the same bytes a time stamp covers, and is null for seal number 1. `tsa_token` is never written: time stamps are stored apart (AUD-7.5). If the object of a seal number already exists, written by another replica in the same interval (AUD-7.6), the replica reads it and continues after it.
- **AUD-7.2.** The seal is signed with a key used for nothing else (Ed25519), except the summaries of the expiry (AUD-9.3a), which take the place of the records that the seals protected.
- **AUD-7.3.** Seals are stored in a place **different** from the store of the audit log, with different credentials. The credentials of Accipiter over that place allow adding and reading, not modifying or deleting.
- **AUD-7.4.** If the seals place is unavailable, Accipiter keeps serving, records an alarm and retries. If more than 1 hour **[Default]** passes without being able to seal, AUD-1.2 applies.
- **AUD-7.5.** **Time stamps from outside.** `[[audit.timestamps]]` declares up to two RFC 3161 time-stamp services. Two run by different organizations are recommended; with two, the time of a seal does not rest on one party. After a seal is stored, Accipiter asks each declared service for a time stamp over it. The request is a `TimeStampReq` (version 1) with the SHA-256 of the seal's bytes as its message imprint, a 64-bit nonce drawn through the randomness port, and `certReq = true`. Only that hash leaves the company (OPS-2.7). Each time stamp is stored in the seals place, and in its copy (OPS-2.12), as `seals/<seal number>.<service name>.tsr`. Sealing never waits for a time stamp. More than two entries, a `name` that is not 1 to 64 characters of `a`–`z`, `0`–`9`, `_` and `-` or that two entries share, or a `url` that is not `https://` (`http://` only in development mode) stop the start with `ACC_ADM_CONFIG_INVALID`, naming the key.
- **AUD-7.7.** **Checking a time stamp.** A response is accepted only if all of these hold:
  - its status is `granted`;
  - its CMS signature verifies with the public key of the certificate declared for that service (pinned; no chain is built);
  - the signed `messageDigest` equals the digest of its `TSTInfo`;
  - the message imprint equals the seal's hash, and the nonce is the one sent;
  - `genTime` is within 300 seconds **[Default]** of the replica's clock.

  Signatures are verified with `aws-lc-rs` (TEC-3.1): RSA (PKCS #1 v1.5 or PSS) and ECDSA (P-256, P-384), with SHA-256 or SHA-384. The formats are read with the crates of TEC-3, never by a parser of Accipiter's own.
- **AUD-7.8.** **A missing time stamp.** A service that fails or answers with a response refused by AUD-7.7 raises the alarm `seal_timestamp_failed` (OPS-5.7: the record and the metric carry only the type; the service and the cause go to the technical log). The alarm closes when a round obtains a time stamp from every declared service. At each following seal, Accipiter asks again for every seal of the last 24 hours **[Default]** that lacks that service's time stamp. A time stamp is never a condition to serve or to seal. Verification (AUD-8.3, AUD-8.4) checks every stored time stamp as AUD-7.7 does, without the clock condition. It reports invalid and missing time stamps in `timestamps` (AUD-8.3a), without changing the answer.
- **AUD-7.6.** With several replicas, only one issues the seal in each interval. How it is chosen is an internal detail; a duplicate seal is not an error.

## Fields, configuration and codes

```toml
[audit]
retention_days = 1825                 # default from 0.6.0 (ADM-10.12)
group_commit_ms = 5
group_max_records = 256
confirm_timeout_ms = 2000
seal_interval_seconds = 60
seal_max_delay_seconds = 3600
sealed_key = "secret:accipiter_audit_master_key"
seal_signing_key = "secret:accipiter_audit_seal_key"

[audit.store]                         # takes no key: the audit log lives in [storage.durable] (OPS-2.1)
[audit.seal_store]                    # takes no key: the seals live in [storage.seals] (OPS-2.1)

[[audit.timestamps]]                  # optional, at most two (AUD-7.5)
name = "tsa-a"
url = "https://tsa-a.example/tsr"
certificate = "secret:tsa_a_certificate"   # PEM of the certificate that signs the time stamps

[audit.forward]                       # optional (AUD-8.6, AUD-8.7)
otlp_endpoint = "https://siem.example.com:4318"
authorization = "secret:audit_forward_authorization"   # optional
batch_max_records = 512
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
| 7 | One hundred simultaneous requests, with a store that confirms each write after 100 ms | All confirmed in at most two writes after the one in flight; no request waits more than about 300 ms | AUD-6.3 |
| 8 | Three hundred simultaneous records with `group_max_records = 256` | Two groups of the next writes, of 256 and 44 records, after the one in flight; consecutive sequence numbers | AUD-6.3, AUD-6.5 |
| 9 | A group whose write fails, then a new request | No record of the failed group is confirmed; the next group starts at the same position | AUD-6.5 |
| 10 | The confirmation of a group is lost and the next group meets its object | The chain continues after the earlier group; nothing is overwritten | AUD-6.5 |
| 11 | Verifying a chain with an object whose content is a single record and not an array | `ACC_AUD_INTEGRITY_BROKEN`; the object is not changed | AUD-6.5 |
| 12 | A store that does not answer for 10 s | Each waiting request is answered `ACC_AUD_UNAVAILABLE` 2 s after its record joined a group; no data leaves | AUD-6.6 |
| 13 | Two time-stamp services declared; a seal is issued | Two `.tsr` files next to the seal; each verifies with its pinned certificate | AUD-7.5, AUD-7.7 |
| 14 | A response whose nonce differs from the request | Refused; alarm `seal_timestamp_failed`; asked again at the next seal | AUD-7.7, AUD-7.8 |
| 15 | A response signed by a certificate other than the declared one | Refused; alarm | AUD-7.7 |
| 16 | Both services down for one hour | Sealing and serving continue; when they return, every seal of that hour is time-stamped | AUD-7.8 |
| 17 | One byte of a stored `.tsr` file changed | Verification reports a discrepancy on that seal | AUD-7.8 |
| 18 | The request sent to a service | Holds only the seal's hash and the nonce; no record, name or data | AUD-7.5 |
| 19 | A seal is issued | `seals/<20 digits>.json` holds its canonical form; the signature verifies with the public key whose SHA-256 is its `kid` | AUD-7.1a |
| 20 | Two replicas write the same seal number | The second reads the first and issues the next number; nothing is overwritten | AUD-7.1a, AUD-7.6 |
| 21 | Seal number 1, then seal number 2 | Number 1 has a null `prev_seal_hash`; number 2 carries the SHA-256 of the stored bytes of number 1 | AUD-7.1a |
| 22 | Two replicas write the first record of a day at once | One `audit-keys/<day>.json`; both records decrypt with the same period key | AUD-5.2a |
| 23 | `audit.sealed_key` of 31 bytes | Accipiter does not start, `ACC_OPS_SECRET_INVALID` | AUD-5.2a |
| 24 | The sealed part of record 5 copied into record 6 of the same chain | Decryption fails: the associated data differ | AUD-5.2b |
| 25 | A `request` record | `sealed.period` is its UTC day; decrypted with the period key, it gives the request and the security context | AUD-5.2b, AUD-3.2 |
