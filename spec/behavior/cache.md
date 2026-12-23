# Cache

## Purpose

How Accipiter stores results to answer faster without ever changing an answer: what is stored,
under which key, in which tiers, how entries are encrypted, evicted, withdrawn and purged.

## Depends on

[`request-path.md`](request-path.md) (REC-7, REC-8.5), [`session/publications.md`](session/publications.md) (SES-6.7, SES-6.8), [`receipt/result-fingerprint.md`](receipt/result-fingerprint.md), [`../architecture/secrets-and-keys.md`](../architecture/secrets-and-keys.md), [`identity/token-validation.md`](identity/token-validation.md) (IDN-4).

What this file relies on:

| Source | For |
|---|---|
| Menura PLN-3 | The key: `cache_key.key`, which already covers question, permissions and data versions |
| Menura executor contract, `REXE-04` | Only what was read at guaranteed versions is stored |
| Arrow IPC format | Form of the stored result |
| Authenticated encryption (AES-256-GCM **[Default]**) | Encryption and seal of what is stored outside memory |

## CCH-1 Principles

- **CCH-1.1.** The result cache is only an acceleration. Deleting it whole, at any moment, MUST NOT change any result or produce any error: only the response time changes.
- **CCH-1.2.** Accipiter does not decide which results are equal. Two requests share a result only if Menura gave them the same `cache_key.key`.
- **CCH-1.3.** The key is used as Menura delivers it. Accipiter MUST NOT shorten it, combine it with other values or derive another from the request.
- **CCH-1.3a.** **Partition by engine.** The cache is divided into partitions by (dialect, exact engine version): an entry is looked up and stored only in the partition of the engine that computed it. Within a partition, the key is used unchanged. When the engine version changes, the previous partition stops being used and is evicted. The compiler version is not needed: if the SQL changes between versions, `plan_hash` changes and the key with it; if it does not change, the result is the same and sharing is correct. **[Verified: Menura specification author, executor contract of Menura 1.2.0, 2026-11-28]**
- **CCH-1.4.** A result is reached only after the request that asks for it is identified, pinned and compiled (stages 2, 4 and 5). No function, in any door or command, reads the cache by key.
- **CCH-1.5.** A result with data versions does not expire by time. There is no configurable time to live for the result cache.
- **CCH-1.6.** The cache is not a data source: no query runs over it.

## CCH-2 What is stored and what is not

- **CCH-2.1.** A result is stored only if **all** these conditions hold: `cache_key.data_versions` is not null; the result was obtained complete and without error; it passed the schema check (REC-8.5); the version guarantee held (`REXE-04`); and its size does not exceed the maximum per entry.
- **CCH-2.2.** Errors, cancelled results, interrupted results and results of live tables are not stored.
- **CCH-2.3.** The maximum per entry is 64 MiB **[Default]**. A larger result is delivered normally and not stored.
- **CCH-2.4.** Each entry contains: the result in Arrow IPC format; its fingerprint and its number of rows (`receipt/result-fingerprint.md`); the instant of computation; the engine and its version; `plan_hash`; and the list of data versions read (table and `data_token`).
- **CCH-2.5.** An entry MUST NOT contain the identity of who computed it, their token or their security context.
- **CCH-2.6.** The compiled plan is not stored in the cache **[Default]**: compiling takes milliseconds and must always be done with the permissions of the request.

## CCH-3 Two tiers

- **CCH-3.1.** **Memory tier.** Belongs to each replica of Accipiter, with a cap in bytes mandatory in the configuration.
- **CCH-3.2.** **Shared tier.** Common to every replica, with a mandatory cap in bytes. It is optional: without it, Accipiter works with the memory tier only.
- **CCH-3.3.** On a lookup: first memory, then the shared tier. An entry found in the shared tier MAY be copied to memory.
- **CCH-3.4.** Writing to the shared tier does not delay the response: it happens after delivery. If it fails, it is counted in the metrics and nothing else.
- **CCH-3.5.** If the shared tier does not answer within 50 milliseconds **[Default]**, the lookup is treated as a miss (REC-7.4).

## CCH-4 Encryption and seal

- **CCH-4.1.** Every entry that leaves the memory of the process (shared tier) MUST be encrypted with authenticated encryption, with a key used for nothing else (`architecture/secrets-and-keys.md`).
- **CCH-4.2.** Encryption MUST bind the entry to its cache key: `cache_key.key` enters as authenticated associated data. An entry copied under another key does not decrypt.
- **CCH-4.3.** Before delivering any data of an entry, Accipiter MUST verify the complete entry. If it does not verify, the entry is removed, a `security` event is recorded and the request continues to execution (REC-7.4).
- **CCH-4.4.** When the encryption key of the cache changes, earlier entries stop being read and are treated as misses. They are not migrated.
- **CCH-4.5.** The memory tier is not encrypted: it lives only in the memory of the main process and is never written to disk.

## CCH-5 Eviction

- **CCH-5.1.** Entries are evicted only for space (CCH-1.5), for withdrawal (CCH-6) or by a purge (CCH-7).
- **CCH-5.2.** Order of eviction: first, the entries whose data versions no longer belong to any kept publication; then, the least recently used.
- **CCH-5.3.** An entry being delivered is not evicted until that delivery ends.

## CCH-6 Withdrawn publication

- **CCH-6.1.** When a publication is marked as withdrawn (SES-6.8), Accipiter MUST remove, from both tiers, every entry that read any data version **introduced by that publication**: that is, a `data_token` that appears in it and not in the previously adopted publication.
- **CCH-6.2.** Entries that read only versions shared with publications not withdrawn are kept.
- **CCH-6.3.** The removal MUST complete before Accipiter serves again a request that could reach those entries. While it lasts, those versions are treated as not cacheable.
- **CCH-6.4.** The withdrawal and the number of entries removed are recorded as a `system` event.

## CCH-7 Purge

- **CCH-7.1.** Purging requires `accipiter:admin`. Ranges of a purge: everything; one table (all its versions); or one publication.
- **CCH-7.2.** The purge is recorded as an `admin` action, with its range and the number of entries removed.
- **CCH-7.3.** The purge reaches both tiers and every replica. A replica that could not confirm the purge MUST empty its memory tier before serving from it again.

## CCH-8 The other caches

| Cache | Key | Stops being valid | Stated in |
|---|---|---|---|
| Loaded model | Model version and catalog schema document (DIS-2.5a) | When no ticket can pin it (SES-6.7) | `admin/models.md` |
| Catalog per permission profile | Model and permissions fingerprint (`catalog_version`) | When the model changes | `discover/catalog.md` |
| Lists of values | As a result: it is one more query | As a result | `discover/values-and-freshness.md` |
| Issuer keys | Issuer | IDN-4 | `identity/token-validation.md` |

- **CCH-8.1.** Lists of values have no separate cache: they are obtained through the normal request path and use the result cache, with their Menura key.
- **CCH-8.2.** None of these caches stores anything indexed by person. What depends on permissions is indexed by the permissions fingerprint.

## CCH-9 Measurement

- **CCH-9.1.** Accipiter publishes, per tier: hits, misses, entries, bytes, evictions by reason, entries discarded for an invalid seal and failures of the shared tier.
- **CCH-9.2.** Metrics MUST NOT contain cache keys, identities or table names.

## Fields, configuration and codes

```toml
[cache]
enabled = true
max_entry_bytes = 67108864            # 64 MiB

[cache.memory]
max_bytes = 2147483648                # mandatory

[cache.shared]                        # optional
max_bytes = 53687091200               # mandatory if the section exists
lookup_timeout_ms = 50
encryption_key = "secret:accipiter_cache_key"
```

The cache produces no errors toward the client. Its failures are events:

| Event | Rule |
|---|---|
| `ACC_CCH_ENTRY_CORRUPT` | CCH-4.3 |
| `ACC_CCH_SHARED_UNAVAILABLE` | CCH-3.5 |
| `ACC_CCH_PURGED` | CCH-7.2 |
| `ACC_CCH_PUBLICATION_WITHDRAWN` | CCH-6.4 |

## Test cases

| # | Case | Expected result | Rule |
|---|---|---|---|
| 1 | The whole cache is deleted in the middle of a load | Same results, same fingerprints, no error | CCH-1.1 |
| 2 | Two users with different roles, same question | Two keys; neither receives the result of the other | CCH-1.2 |
| 3 | Two users with the same permissions, same question | The second receives the stored result, with its own receipt | CCH-1.2, REC-7.3 |
| 4 | A search for a function that reads the cache by key | None exists in any door or command | CCH-1.4 |
| 5 | A result stored 30 days ago, data unchanged | Served | CCH-1.5 |
| 6 | Mergus publishes, and the queried table did not change | The same stored result is served | CCH-1.2 |
| 7 | Mergus publishes, and the queried table changed | New key; executed | CCH-1.2 |
| 8 | A query over a live table | Not stored | CCH-2.2 |
| 9 | A query with an error | Not stored | CCH-2.2 |
| 10 | A result of 65 MiB | Delivered; not stored | CCH-2.3 |
| 11 | Inspection of an entry | No identity, token or security context | CCH-2.5 |
| 12 | A direct read of the shared tier | Unreadable content | CCH-4.1 |
| 13 | An entry copied under the key of another | Does not decrypt; removed; event | CCH-4.2 |
| 14 | One byte altered in an entry | No data of it is delivered; recomputed | CCH-4.3 |
| 15 | The shared tier is down | Requests are served | CCH-3.5 |
| 16 | The shared tier is slow (1 s) | The lookup is abandoned at 50 ms | CCH-3.5 |
| 17 | Two replicas: one computes, the other receives the same question | The second takes it from the shared tier | CCH-3.3 |
| 18 | The encryption key changes | Earlier entries are ignored | CCH-4.4 |
| 19 | The cache is full | Entries of versions no longer kept leave first | CCH-5.2 |
| 20 | A publication is withdrawn | Its entries disappear; those of shared versions stay | CCH-6.1, CCH-6.2 |
| 21 | A request during the withdrawal | Does not receive a withdrawn entry | CCH-6.3 |
| 22 | Purge of one table | Its entries disappear on every replica; `admin` record | CCH-7 |
| 23 | A purge without `accipiter:admin` | 403 | CCH-7.1 |
| 24 | Metrics | No keys, identities or tables | CCH-9.2 |
