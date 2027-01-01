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

- **CCH-1.1.** The result cache is only an acceleration. Deleting it whole, at any moment, MUST NOT change any result or produce any error: only the response time changes. So a stored or shared result is given only while the publication of the request can be read: past its `readable_until`, by the injected clock, the request ends as its execution would (EXD-4.7, SES-7.4, SES-7.5).
- **CCH-1.2.** Accipiter does not decide which results are equal. Two requests share a result only if Menura gave them the same `cache_key.key`.
- **CCH-1.3.** The key is used as Menura delivers it. Accipiter MUST NOT shorten it, combine it with other values or derive another from the request.
- **CCH-1.3a.** **Partition by engine.** The cache is divided into partitions by (dialect, exact engine version): an entry is looked up and stored only in the partition of the engine that computed it. Within a partition, the key is used unchanged. When the engine version changes, the previous partition stops being used and is evicted. The compiler version is not needed: if the SQL changes between versions, `plan_hash` changes and the key with it; if it does not change, the result is the same and sharing is correct. **[Verified: Menura specification author, executor contract of Menura 1.2.0, 2026-11-28]**
- **CCH-1.4.** A result is reached only after the request that asks for it is identified, pinned and compiled (stages 2, 4 and 5). No function, in any door or command, reads the cache by key.
- **CCH-1.5.** A result with data versions does not expire by time. There is no configurable time to live for the result cache.
- **CCH-1.6.** The cache is not a data source: no query runs over it.
- **CCH-1.7.** **Without the section, no cache.** An installation whose configuration has no `[cache]`, or has `enabled = false`, looks nothing up and stores nothing, and answers as 0.7.0 did. An upgrade therefore takes no more memory than sharing executions does, whose total is stated in REC-9.1b.
- **CCH-1.8.** **What a hit tells.** A stored result answers sooner, so a user can learn that someone with the same permissions asked the same question since the last change of the data. This is accepted: whoever could learn it may already see the same result.

## CCH-2 What is stored and what is not

- **CCH-2.1.** A result is stored only if **all** these conditions hold: `cache_key.data_versions` is not null; the result was obtained complete and without error; it passed the schema check (REC-8.5); the version guarantee held (`REXE-04`); and its size does not exceed the maximum per entry.
- **CCH-2.1a.** The size of an entry is that of its Arrow IPC stream, uncompressed. While a result is delivered, its batches are gathered in memory for the entry; what is being gathered counts in the cap of the memory tier. When it would exceed the maximum per entry, or the cap leaves no room after eviction, what was gathered is dropped and the delivery goes on: gathering never delays nor stops a delivery.
- **CCH-2.1b.** A result whose client left before the end is stored when the execution ended for other requests that share it (REC-9.3); otherwise the execution was cancelled and there is nothing to store.
- **CCH-2.2.** Errors, cancelled results, interrupted results and results of live tables are not stored.
- **CCH-2.3.** The maximum per entry is 64 MiB **[Default]**. A larger result is delivered normally and not stored.
- **CCH-2.4.** Each entry contains: the result in Arrow IPC format; its fingerprint and its number of rows (`receipt/result-fingerprint.md`); the instant of computation; the engine and its version; `plan_hash`; and the **list of versions**.
- **CCH-2.4c.** **The list of versions.** One pair `{"table", "token"}` for each table read (RCP-2.3): the `name` and the `data_token` of its manifest entry, sorted by `table`. A query answered from a summary reads the summary; its entry also lists the base table of that summary, with the `data_token` of the manifest pinned, because withdrawing or purging the base must reach what was computed from it. Which table is the base is stated by the check of kind `summary` that `integrity_checks` of Menura gives for the loaded model (CHK-3); if it cannot be known, the result is not stored. Every comparison of this file is between whole pairs: the same token in another table is another version.
- **CCH-2.4a.** **The limits are those of who asks.** The number of rows and the bytes of LIM-6.2 are part of the entry. A hit that exceeds the effective maximum of rows or of bytes of the request (REC-8.2, LIM-6.2), or the rows its format admits (REC-2.8), ends with the same error the execution would have ended with, and delivers nothing.
- **CCH-2.4b.** **What the receipt of a hit states.** `computed_at`, the engine, its version and the fingerprint come from the entry; everything pinned (model, publication, session, table versions and their freshness) comes from the request that is being answered.
- **CCH-2.5.** An entry MUST NOT contain the identity of who computed it, their token or their security context.
- **CCH-2.6.** The compiled plan is not stored in the cache **[Default]**: compiling takes milliseconds and must always be done with the permissions of the request.

## CCH-3 Two tiers

- **CCH-3.1.** **Memory tier.** Belongs to each replica of Accipiter, with a cap in bytes mandatory in the configuration.
- **CCH-3.2.** **Shared tier.** Common to every replica, with a mandatory cap in bytes. It is optional: without it, Accipiter works with the memory tier only. It lives in the work place (OPS-2): each entry is the object `cache/<dialect>/<engine version>/<format>-<key identifier>/<key>`, where `<format>` and `<key identifier>` are those of CCH-4.2a, the second in lower-case hexadecimal, and `<key>` is `cache_key.key` as Menura delivers it. Two replicas with different formats or keys, as in an upgrade, therefore never meet in one name. In an installation with one replica and local places, it is a directory of the computer, and keeps the cache across restarts.
- **CCH-3.3.** On a lookup: first memory, then the shared tier. An entry found in the shared tier is copied to memory once it is verified (CCH-4.3).
- **CCH-3.4.** Writing to the shared tier does not delay the response: it happens after delivery. If it fails, it is counted in the metrics and nothing else.
- **CCH-3.4a.** At most 8 writes to the shared tier are pending in a replica **[Default]**. One more is not stored there, and is counted. An entry that already exists under the same key is not written again. What waits to be written counts in the cap of the memory tier; without room there, it is not written to the shared tier. A write that fails is counted and not tried again.
- **CCH-3.5.** If the shared tier has not begun to answer within 50 milliseconds **[Default]**, or the complete entry has not arrived within 2 seconds **[Default]**, the lookup is treated as a miss (REC-7.4). A replica reads one key of the shared tier once at a time: the requests that ask for the same key meanwhile wait for that read, within the same two limits. The buffer of a read counts in the cap of the memory tier, and without room there the lookup is a miss. The size of the object is known before its content is read; one larger than `max_entry_bytes` and what CCH-4.2a adds to it is a miss.
- **CCH-3.5a.** After 5 failures in a row, counting an answer out of time, a replica neither reads nor writes the shared tier for 30 seconds **[Default]**; then one single request tries it, and the others go on without it until that one is answered, so that a store that is down does not slow every request. It records `ACC_CCH_SHARED_UNAVAILABLE` once when it stops asking, never once per request, and the same event with `recovered` when an answer arrives again. It is an entry of the technical log with that `code` and `outcome` `unavailable` or `recovered` (OPS-5.2), not a record of the audit log: a store that is down is not an act of anyone.

## CCH-4 Encryption and seal

- **CCH-4.1.** Every entry that leaves the memory of the process (shared tier) MUST be encrypted with authenticated encryption, with a key used for nothing else (`architecture/secrets-and-keys.md`).
- **CCH-4.2.** Encryption MUST bind the entry to its place: the associated data is the RFC 8785 canonical JSON of `{"dialect", "engine_version", "format", "key"}`, where `key` is `cache_key.key`. An entry copied under another key or another engine does not decrypt.
- **CCH-4.2a.** **Form of the object.** The bytes `ACCCACHE`; the format version, one byte, `2` (`1` before 0.11.0, whose entries carry a fingerprint of another algorithm, RCP-3.4a, and are therefore misses); the identifier of the encryption key, the first 8 bytes of the SHA-256 of the text `accipiter-cache-key` followed by the key; a nonce of 12 random bytes, new for each entry (ENG-4.2); and the ciphertext with its tag. Inside, in this order: the length of the metadata in 4 bytes, big-endian; the metadata, canonical JSON with what CCH-2.4 lists and the mark of CCH-7.4; and the Arrow IPC stream. Nothing readable from outside tells a table, a person or a value.
- **CCH-4.3.** Before delivering any data of an entry, Accipiter MUST verify the complete entry. If it does not verify, the entry is removed, a `security` record with only `asked.action = "cache_entry_corrupt"` is written (AUD-2.1), the alarm of the same name is raised and the request continues to execution (REC-7.4). Entries of another format or key have another name (CCH-3.2), so this replica never finds them; an object whose first bytes contradict its name does not verify.
- **CCH-4.4.** When the encryption key of the cache changes, earlier entries have another name and are misses. They are not migrated, and leave with CCH-5.4.
- **CCH-4.5.** The memory tier is not encrypted: it lives only in the memory of the main process and is never written to disk.

## CCH-5 Eviction

- **CCH-5.1.** Entries are evicted only for space (CCH-1.5), for withdrawal (CCH-6) or by a purge (CCH-7).
- **CCH-5.2.** **Order of eviction.** In memory: first, the entries with a version that no kept publication has; then, the least recently used. In the shared tier: the ones written longest ago, because a store does not say when an object was last read.
- **CCH-5.3.** An entry being delivered is not evicted until that delivery ends.
- **CCH-5.4.** **The cap of the shared tier.** Every 10 minutes **[Default]** one replica, the one that writes `cache-passes/<start of the period>/claim` only if absent (OPS-2.3), lists the entries, each with its size and the instant the store gives for its last writing, and removes those written longest ago until at most 90 % of `max_bytes` and of `max_entries` remain. It then writes `cache-passes/<start of the period>/result`: `{"counted_at", "entries", "bytes"}`, what remains. The others read the newest result. Between two passes the tier may exceed its cap by what was written meanwhile. A pass removes at most 20 000 entries **[Default]** and ends when the next one starts; what is left is for the next.
- **CCH-5.4a.** **What else a pass removes.** The folders of a dialect, engine version, format and key identifier (CCH-3.2) where nothing was written for 7 days **[Default]**, except the one that the replica making the pass uses; and the objects of `cache-passes/` older than a day.
- **CCH-5.4b.** **The cache never fills the work place.** `shared.max_bytes` is at most 80 % of `storage.work.max_bytes`. When the bytes of the work place reach that 80 %, no replica writes entries until a pass lowers them, and closed sessions keep their room (OPS-2.6). The bytes that a replica counts for the work place are set again from the store at the first listing of each period, because the other replicas also write and delete there.
- **CCH-5.5.** The shared tier has at most 100 000 entries **[Default]**. On an S3 store a pass over them costs about a hundred requests to list, and as many as entries are removed, at most 20 000: the interface of the store deletes one object at a time, without asking for it first.

## CCH-6 Withdrawn publication

- **CCH-6.1.** When a publication is marked as withdrawn (SES-6.8), Accipiter MUST NOT use again, in either tier, any entry whose list of versions (CCH-2.4c) has a pair **introduced by that publication**: one that its manifest has and the manifest it names as the previous one does not. Without a previous one, or when the catalog no longer has the previous manifest, every version of it is introduced by it.
- **CCH-6.2.** Entries with no pair introduced by a withdrawn publication are kept, also when that publication has all their pairs. If a pair is introduced by a withdrawn publication, a later publication that still has it does not save the entry: CCH-6.1 wins.
- **CCH-6.3.** Each replica keeps the set of the versions introduced by withdrawn publications. It is complete before the replica uses the cache for the first time, and grows in the same read of the pointer in which a new marker appears, before any request sees that read (SES-6.5). An entry with one of those versions is a miss and is removed, and a result that reads one is not stored.
- **CCH-6.3a.** The set holds what every withdrawn publication introduced while the Mergus catalog has its marker, also past its `readable_until`: no request can pin it then, but a later publication may still have a version it introduced. Mergus never deletes a manifest (MG-REQ-0257), so one that is missing is one that cannot be read, as below; a replica that already read it keeps what it introduced in the set and goes on. **When it cannot be known.** At start, a replica uses no cache until it has read every marker and the manifests they need. Later, if a read of the markers, or of a manifest they need, fails, the replica keeps the last complete set while a complete read ended less than two intervals of SES-6.1 ago; from then on it uses no cache until one ends. The age is measured by a clock that only goes forward (ENG-4.2), from the **start** of the last complete read, and it is looked at in each lookup. A source that is down does not stop the reads of the Mergus catalog, so LIM-9.5 holds; if the catalog itself is down longer than two intervals, exact versions can no longer be vouched for and LIM-9.5 yields to this rule.
- **CCH-6.4.** The withdrawal is recorded as a `system` event, once per publication and replica, with `asked.action = "cache_publication_withdrawn"`, `asked.manifest_id` and, in `outcome.entries_removed`, the number of entries that replica removed from its memory. A replica records at start every withdrawal it finds.

## CCH-7 Purge

- **CCH-7.1.** Purging requires `accipiter:admin`. Ranges of a purge: everything; one table (all its versions); or one publication.
- **CCH-7.2.** The purge is recorded as an `admin` action: a start record with its range, confirmed **before** the mark is written (if it cannot be written, nothing is purged and the answer is `ACC_AUD_UNAVAILABLE`), and an end record with the number of the mark, in `outcome.mark`, or the error code. Both carry the range asked in `asked.range`, with `asked.table` or `asked.manifest_id` when it has one.
- **CCH-7.3.** The purge reaches both tiers and every replica. A replica that could not confirm the marks (CCH-7.4b) MUST stop using the cache and empty its memory tier.
- **CCH-7.4.** **A purge is a mark, not a search.** It writes in the durable place `cache-marks/<number>.json`, with the next number in ten digits, from 1, only if absent (OPS-2.3); if another took the number, it tries the next one. A mark is never removed, changed nor numbered again, which is why it is not in the work place, where everything expires (OPS-2.5). Its content is `{"number", "at", "range"}`, where `range` is the object of CCH-10.2 that was applied. Every entry holds in its sealed metadata the number of the last mark the replica knew when the execution **began**. An entry is not used, and is removed when found, when a mark with a greater number covers it: `all` covers every one; `table`, those with a pair of that table; `publication`, those with a pair introduced by it (CCH-6.1), or every one for a replica that reads the mark when the catalog no longer has that manifest. An entry whose number is greater than the last mark the replica knows makes it read the marks again, and is a miss until it knows that number. No clock takes part, so a difference between the clocks of two replicas never revives an entry.
- **CCH-7.4a.** A replica reads the marks once, at start, and then only the new ones; it ignores those before the last of range `all`. When 1 000 marks **[Default]** count after the last `all`, the next purge is made of range `all`, and says so in its answer.
- **CCH-7.4b.** **When each replica knows it.** The replica that receives the purge applies it before answering. The others read the marks with the interval of SES-6.1, in a task of their own, so that a Mergus catalog that does not answer never delays them, and at start before using the cache. A mark of range `publication` whose manifest the catalog has not given within half an interval covers every entry, as when it is gone (CCH-7.4). A replica whose last complete read of the marks began more than two of those intervals ago does what CCH-7.3 says; the age is measured and looked at as in CCH-6.3a. A purge has therefore taken effect everywhere two intervals after its answer.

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
- **CCH-9.3.** `accipiter_cache_hits_total` counts by `tier`. The other metrics of the cache are in the table of OPS-5.4; none has a label other than `tier` and `reason`.

## CCH-10 The two functions of the administrator

- **CCH-10.1.** `GET /v1/admin/cache` answers `{"enabled", "partition", "memory", "shared", "last_mark"}`. `partition` is `{"dialect", "engine_version"}`; `memory` is `{"entries", "bytes", "max_bytes"}` of the replica that answers; `shared` is `null` without that tier, or `{"entries", "bytes", "max_bytes", "counted_at", "available"}` as the last pass left it (CCH-5.4), with `null` in the first two and in `counted_at` before the first pass. With the cache off, `enabled` is `false` and the rest is `null`.
- **CCH-10.2.** `POST /v1/admin/cache/purge` takes `{"range": "all"}`, `{"range": "table", "table"}` or `{"range": "publication", "manifest_id"}`. `table` is the `name` the manifest gives the table (RCP-2.3), compared exactly. A name that no table has is valid, because a table may have left the publication. It answers `{"mark", "range", "table_in_publication", "removed_here", "effective_everywhere_in_seconds"}`: the range that was applied (CCH-7.4a) and, for a table, whether the publication in use has it, so that a misspelled name is seen; `null` when the purge did not ask for a table. A purge of a table that was applied as `all` states it too.
- **CCH-10.3.** Another body answers `ACC_CCH_PURGE_INVALID` with its `location`, a JSON Pointer; so does a publication whose manifest the Mergus catalog does not have, on `/manifest_id`. If the mark cannot be written, the answer is `ACC_CCH_PURGE_UNAVAILABLE`: the replica that answers has emptied its memory, the others have not, and the purge has to be asked again. With the cache off, a purge still writes its mark, because another replica may have it on.

## CCH-11 The configuration

- **CCH-11.1.** **Keys of 0.8.0.** Out of these ranges a value is `value not allowed`: `max_entry_bytes` 1 MiB to 1 GiB and not above `cache.memory.max_bytes`; `memory.max_bytes` from 64 MiB; `shared.max_bytes` from 64 MiB and not above 80 % of `storage.work.max_bytes`; `shared.max_entries` 1 000 to 1 000 000; `lookup_timeout_ms` 1 to 1 000; `read_timeout_ms` 100 to 30 000. `[cache.memory]` is mandatory with `enabled = true`, and `encryption_key` with `[cache.shared]`; that key is unlike every other (OPS-4.3a).

## Fields, configuration and codes

```toml
[cache]
enabled = true
max_entry_bytes = 67108864            # 64 MiB

[cache.memory]
max_bytes = 2147483648                # mandatory

[cache.shared]                        # optional
max_bytes = 53687091200               # mandatory if the section exists
max_entries = 100000
lookup_timeout_ms = 50
read_timeout_ms = 2000
encryption_key = "secret:accipiter_cache_key"
```

The cache gives no error to a client that asks for data. Its failures are events:

| Event | Rule |
|---|---|
| `ACC_CCH_ENTRY_CORRUPT` | CCH-4.3 |
| `ACC_CCH_SHARED_UNAVAILABLE` | CCH-3.5 |
| `ACC_CCH_PURGED` | CCH-7.2 |
| `ACC_CCH_PUBLICATION_WITHDRAWN` | CCH-6.4 |

The purge has two codes of its own:

| Code | Rule | Class |
|---|---|---|
| `ACC_CCH_PURGE_INVALID` | CCH-10.3 | `invalid_request` |
| `ACC_CCH_PURGE_UNAVAILABLE` | CCH-10.3 | `unavailable` |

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
| 25 | An installation of 0.7.0 upgraded without touching its configuration | Starts, stores nothing, takes no memory for it | CCH-1.7 |
| 26 | A result of 200 000 rows stored by the lane `screen`, asked by a lane with a maximum of 100 000, and asked in `json` | `REXE-01`; the error of REC-2.8; no data | CCH-2.4a |
| 27 | A hit after a publication that did not change the table | The receipt has the new publication, the first `computed_at` and the same fingerprint | CCH-2.4b |
| 28 | The store answers in time and the entry of 60 MiB does not arrive in 2 s | Executed | CCH-3.5 |
| 29 | The shared tier down during 1 000 requests, one after another, in 30 s | At most 5 of them wait for it; one event | CCH-3.5a |
| 29a | The same after 30 s, 100 at once | One tries it; the others do not wait | CCH-3.5a |
| 29b | 100 requests at once for one key that is only in the shared tier | One read of the store | CCH-3.5 |
| 30 | An entry moved to the partition of another engine | Does not decrypt; removed; event | CCH-4.2 |
| 31 | Two replicas with different encryption keys, or formats, at once | Neither reads, removes nor reports the entries of the other | CCH-3.2, CCH-4.3 |
| 32 | The shared tier above its cap, with three replicas | One replica removes, the oldest first, down to 90 % | CCH-5.4 |
| 33 | A purge while an execution that began before it is running | Its result is delivered; its entry is never used | CCH-7.4 |
| 34 | Two purges at once on two replicas whose clocks differ by one hour | Two marks with consecutive numbers; no entry covered by either is used | CCH-7.4 |
| 35 | A replica that cannot read the marks during two intervals | Uses no cache, its memory is empty, and it serves | CCH-7.3, CCH-7.4b |
| 36 | An entry covered by a purge is put back in the store by hand | Not used | CCH-7.4 |
| 37 | A purge of `{"range": "table"}` without `table` | `ACC_CCH_PURGE_INVALID` on `/table` | CCH-10.3 |
| 38 | A purge when the audit log cannot write | `ACC_AUD_UNAVAILABLE`; nothing purged | CCH-7.2 |
| 39 | `max_entry_bytes` above `memory.max_bytes` | `cache.max_entry_bytes: value not allowed` | CCH-11.1 |
| 40 | A replica starts with a withdrawn publication whose manifest cannot be read | Serves by executing; uses the cache when it can read it | CCH-6.3a |
| 41 | The withdrawn publication introduced a version that the next publication still has | Its entries are not used, asked from either | CCH-6.1, CCH-6.2 |
| 42 | Two tables with the same token, and one of them is purged | The entries of the other stay | CCH-2.4c, CCH-7.4 |
| 43 | A query answered from a summary, and a purge of its base table | Its entry is not used | CCH-2.4c |
| 44 | The work place is emptied after a purge | No entry computed before the purge is used again; the next mark has the next number | CCH-7.4 |
| 45 | An entry with a number greater than the last mark known | The marks are read; a miss until that number is known | CCH-7.4 |
| 46 | Three replicas write and one removes, for several passes | No replica believes the work place is full | CCH-5.4b |
| 47 | The Mergus catalog does not answer for one interval, and then for three | The cache serves; then only executions | CCH-6.3a |
| 48 | A purge of a table with a misspelled name | `table_in_publication` is `false` | CCH-10.2 |
