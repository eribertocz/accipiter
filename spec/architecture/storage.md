# Storage

## Purpose

Where Accipiter keeps what it stores, the properties each place must have, and what follows from
having no shared in-memory state server.

## Depends on

[`secrets-and-keys.md`](secrets-and-keys.md), [`../behavior/audit/chain-and-seals.md`](../behavior/audit/chain-and-seals.md) (AUD-7.3),
[`../behavior/limits/basic.md`](../behavior/limits/basic.md) (LIM-4.5), [`../behavior/session/tickets.md`](../behavior/session/tickets.md) (SES-7.2, SES-7.3),
[`../doors/api/query.md`](../doors/api/query.md) (API-4.2, API-6.1), [`../behavior/admin/configuration.md`](../behavior/admin/configuration.md) (ADM-2.9a), [`../behavior/admin/operations.md`](../behavior/admin/operations.md) (ADM-8.3), [`../behavior/audit/reading-and-expiry.md`](../behavior/audit/reading-and-expiry.md) (AUD-9.7), [`../behavior/identity/token-validation.md`](../behavior/identity/token-validation.md) (IDN-2.5), [`../behavior/errors.md`](../behavior/errors.md) (ERR-1.7).

## OPS-2 Storage places

Everything Accipiter stores lives in S3-compatible object storage inside the company's
infrastructure, accessed with Accipiter's own S3 client (TEC-4.3, decision 0063).
From 0.5.0, an installation with a single replica may use a local directory for the durable, seals
and work places instead (decision 0111, OPS-2.8 to OPS-2.13).

| Place | Content | Required properties |
|---|---|---|
| **Durable** | Audit log, receipts, registered models, active model and its history, list of adopted publications (SES-6.6), warm plan, withdrawal and revocation marks, public history of the receipt and ticket signing keys (RCP-4.3, SES-2.9) | No automatic expiry; backed up; conditional writes |
| **Seals** | Seals of the audit log | Another bucket and other credentials; append only; locked against change and deletion |
| **Work** | Shared cache tier, job queue and results, exports, list of closed session tickets, daily counts of the use of the metrics and fields (`usage/`, 31 days, DIS-4.4a) | Automatic expiry; disposable |
| **Secrets** | Private keys and credentials | Read only for Accipiter; each component reads only its own |
| **Local temporary disk** | DuckDB temporary directories and slow-client spools | Deleted at the end of each request and at start-up |

- **OPS-2.1.** Each place is declared separately in the configuration, with its own credentials. The audit log lives in the durable place and its seals in the seals place; there is no other key for them. The DuckDB temporary directories live under `storage.local_temp.path`. Every `s3://` place is reached through `[storage.s3]`: `endpoint` (an HTTPS address; HTTP only in development mode), `region`, and `path_style` (`true` for path-style addressing). The seals place MUST NOT share a bucket or credentials with any other (AUD-7.3).
- **OPS-2.2.** Accipiter's credentials on each place carry the least permission: on seals, append and read; on durable, append and read, without delete except for the expiry process, which uses a different credential; on work, read, write and delete, because Accipiter applies the expiry there (OPS-2.5). **In 0.3.0** the credentials are configured by the deployment; Accipiter's side is that its store interface offers no deletion and every write is conditional (OPS-2.3), so it sends the store only reads and conditional writes, and a second write at an existing key is rejected by the store. The test with a credential restricted to append and read on the store of TST-3 enters with the expiry process. From 0.4.0 the store interface of the work place also offers deletion; that of the durable place still offers none.
- **OPS-2.3.** **Conditional writes.** What changes and must be unique (the active model, the claim of a job from the queue) is written with the store's conditional write ("only if absent" or "only if unchanged"). Two replicas cannot activate two different models or claim the same job. On S3 it is the header `If-None-Match: *` for "only if absent" and `If-Match: <ETag>` for "only if unchanged". At start-up Accipiter checks that the store honors it (it creates the same test object twice and expects the second to be rejected). The test object is `_accipiter/probes/<UUIDv7>` in the durable store, created at each start-up and not deleted: the durable store offers no deletion. Without it, Accipiter does not start, with `ACC_OPS_CONDITIONAL_WRITE_UNSUPPORTED`.
- **OPS-2.4.** Every object with business data is encrypted by Accipiter before it is written (CCH-4, JOB-1.4, AUD-5), in addition to any encryption the store offers.
- **OPS-2.5.** Everything in the work place has an expiry, applied by Accipiter and also by an expiry rule of the store itself, as a second barrier. Accipiter applies it by treating an object past its expiry as absent and deleting it when it finds it; the rule of each kind of object says when that is (for closed sessions, SES-7.2). A deletion that fails is not an error of any request: the object stays ignored and the deletion is attempted again the next time it is found. The expiry rule of the store is configured by the deployment, and for each prefix it MUST NOT be shorter than the longest life Accipiter gives an object there: for `closed-sessions/`, `sessions.max_duration_seconds`, because a closed-session object removed before the ticket expires would let that ticket be accepted again. **In 0.3.0** Accipiter writes nothing to the work place: no object appears there. **The cache is the exception:** the objects under `cache/` do not expire by time (CCH-1.5), only for space (CCH-5.4), and an expiry rule of the store on that prefix is allowed with any length, since losing an entry changes no answer (CCH-1.1). `cache-marks/` MUST NOT have one: a purge that is forgotten could revive an entry (CCH-7.4).
- **OPS-2.6.** Each place has a declared size cap (`max_bytes`, the seals place included). At 80 % the alarm `storage_near_full` is raised; at 100 % new writes fail with the code of their own file and what is already stored is untouched.
- **OPS-2.7.** Nothing is stored outside the declared places, and nothing leaves the company's infrastructure, except the hash of a seal sent to a declared time-stamp service (AUD-7.5).

### Places on a local directory (from 0.5.0)

- **OPS-2.8.** **Declaring a local place.** The durable, seals and work places MAY each be a local directory, declared as `url = "file:///<absolute path>"` with no `credentials`. The directory exists and Accipiter can write it, or Accipiter does not start with `ACC_OPS_STORAGE_UNAVAILABLE`. No place's directory is inside another's. The seals directory MUST NOT share a directory tree with the durable one; otherwise Accipiter does not start with `ACC_OPS_SEALS_NOT_SEPARATE` (OPS-2.1). Two other places one inside the other stop the start with `ACC_ADM_CONFIG_INVALID`. The checks run in this order: the directories exist and can be written, then no two places other than the seals nest (on canonical paths), then the seals place is separate. The secrets and local temporary places are directories already and do not change.
- **OPS-2.9.** **One replica.** A local place serves exactly one replica. With any local place and `deployment.expected_replicas` other than 1, Accipiter does not start with `ACC_OPS_LOCAL_PLACE_SHARED`; a one-computer installation declares 1, and from 0.6.0 an absent value counts as 1 with a local place (ADM-10.12). This check runs before any place is opened. At start-up a replica takes an exclusive lock of the operating system on `_accipiter/lock` in each local place and holds it while it runs. If another process holds it, the replica does not start, with `ACC_OPS_LOCAL_PLACE_SHARED`. The lock ends with the process, so a replica that was killed leaves no lock behind.
- **OPS-2.10.** **The rules of OPS-2 on a local directory.**
  - Conditional writes (OPS-2.3). "Only if absent" writes a temporary file in the same directory, flushes it to the disk, and moves it to its name with a move that fails if the name exists. "Only if unchanged" compares the content under the lock of OPS-2.9, then replaces the file in one move. A reader never sees a partial file. The start-up probe of OPS-2.3 runs the same way.
  - A write is confirmed (AUD-6.3, AUD-6.5) only after the file and its directory are flushed to the disk.
  - Encryption by Accipiter (OPS-2.4) is unchanged.
  - Expiry in the work place (OPS-2.5) is applied by Accipiter only: a directory has no expiry rule of its own, so there is no second barrier.
  - The size caps of OPS-2.6 count the bytes of the files in the directory.
  - The interface of the durable and seals places offers no deletion, as on object storage (OPS-2.2).
- **OPS-2.11.** **Protection of the seals by the operating system.** After a seal file is flushed, Accipiter makes it read-only for every user. On Windows, it also adds an access-control entry that denies writing and deleting it, through the crate `accipiter-windows-acl`. On macOS, it also sets the user-immutable flag. On Linux, it also sets the immutable attribute when the process holds the capability to do so. These stop a mistake or another program; they do not stop the owner of the computer. A flag that cannot be set is not an error: the status reports the protection that each seal file has (ADM-6.1).
- **OPS-2.12.** **Copy of the seals outside the computer.** `[storage.seals_copy]` (optional) names a second place: a `file://` directory on another disk, or an `s3://` bucket of the customer with its own credentials, never those of another place. After each seal is stored, Accipiter writes the same bytes, under the same name, to the copy. A failed copy raises the alarm `seal_copy_failed` (OPS-5.7; the cause goes only to the technical log) and is retried at the next seal, which copies every missing seal; the alarm closes when a round leaves no seal missing from the copy. Like every place it declares `max_bytes` (OPS-2.6); an `s3://` copy declares `credentials`, and a `file://` copy declares none (OPS-2.8). A copy whose credentials equal those of another place, that shares a bucket with another place, or whose `file://` directory nests with or equals another place's (OPS-2.8) stops the start with `ACC_OPS_SEALS_NOT_SEPARATE`. It never stops serving and never delays a seal. Verification (AUD-8.3) compares each seal with its copy, and a difference or a missing copy older than one seal interval is reported as a failure.
- **OPS-2.13.** **Declared protection.** The status (ADM-6.1) states the protection of the audit log as one of:
  - `object_storage`: the seals place is `s3://`.
  - `local_with_copy`: the seals place is local and `[storage.seals_copy]` is declared.
  - `local_only`: no copy.

  With `local_only`, the start-up log and the status say that a change or deletion of the seals is detected only while the computer and its disk survive. Accipiter never presents `local_only` as equivalent to `object_storage`.

### Owner of a kept object (from 0.6.0)

- **OPS-2.14.** **Owner digest.** The durable place keeps the owner of a kept receipt (API-4.2) and of a request status (API-6.1) only as an owner digest, never the identity in clear. The input of a digest is the issuer identifier and the subject (IDN-2.5), each as the 8-byte big-endian count of its UTF-8 bytes followed by those bytes. The **keyed form** is `k1:` followed by the lowercase hexadecimal HMAC-SHA-256 of that input under the owner digest key. The **unkeyed form**, written before 0.7.0, is the lowercase hexadecimal SHA-256 of the same input, with no prefix: 64 characters.
- **OPS-2.14a.** **Owner digest key.** The key is `storage.owner_digest_key`, a secret in the form of an encryption key (OPS-4.1a), required from 0.6.0: a configuration without it is invalid, `required` (ADM-2.9a). It is a key of its own (OPS-4.3): at start-up it is compared with the encryption keys as OPS-4.3a states, and a key equal to one of them stops the start with `ACC_OPS_KEY_REUSED`. The durable place never holds it.
- **OPS-2.14b.** **Reading both forms.** From 0.6.0 an owner matches a stored digest in the keyed form when the HMAC of its input equals it, and in the unkeyed form when the SHA-256 of its input equals it; any other stored value matches no owner, and the object answers as a nonexistent one (ERR-1.7). An object is never rewritten to change its form: an unkeyed digest stays until its object is deleted with the audit period it belongs to (AUD-9.7).
- **OPS-2.14c.** **Writing the keyed form.** 0.6.0 writes the unkeyed form, so that a replica of 0.5.0 still reads what it writes during an upgrade (ADM-8.3). From 0.7.0 every new digest is written in the keyed form; a replica of 0.6.0 reads it (OPS-2.14b).

## OPS-3 Consequences of having no shared state server

- **OPS-3.1.** **Per-minute and concurrency limits are per replica.** Each replica counts its own. The configuration declares the expected number of replicas and each applies its share of the limit (LIM-4.5). The daily quota is shared: it is kept in the work place and updated every minute, so it can be exceeded by at most one minute of consumption. **In 0.3.0** there is no daily quota and no share per replica (LIM-4.5 enters later): each replica counts its own per-minute and concurrency limits, and what one replica counts does not change what another admits.
- **OPS-3.2.** **Single execution of identical requests is per replica.** Two identical requests that reach different replicas MAY run twice. The result is the same and the second is cached. **In 0.3.0** there is no cache: two identical requests on two replicas both run, and their result fingerprints are equal.
- **OPS-3.3.** **Closing a session ticket takes effect within seconds.** Each replica reads the list of closed tickets every 5 seconds **[Default]**. A closed ticket MAY keep working for up to 5 seconds on another replica (SES-7.2). If the list could not be read for 60 seconds, SES-7.3 applies.
- **OPS-3.4.** **Alternative.** If one of these behaviors stops being acceptable, the remedy is to add a shared in-memory state server, at the cost of one more server to operate and one more dependency under TEC-2.

## Configuration

```toml
[storage.durable]
url = "s3://accipiter-durable"
credentials = "secret:storage_durable"
max_bytes = "200GB"

[storage.durable_expiry]              # separate credential, only for expiry
credentials = "secret:storage_durable_expiry"

[storage.seals]
url = "s3://accipiter-seals"          # another bucket
credentials = "secret:storage_seals"
max_bytes = "20GB"

[storage.s3]                          # how every s3:// place is reached
endpoint = "https://s3.company.example"
region = "us-east-1"
path_style = true

[storage.seals_copy]                  # optional, recommended with a local seals place (OPS-2.12)
url = "s3://accipiter-seals-copy"     # or file:///<absolute path>, then without credentials (OPS-2.8)
credentials = "secret:storage_seals_copy"   # s3:// only; never those of another place
max_bytes = "20GB"

[storage.work]
url = "s3://accipiter-work"
credentials = "secret:storage_work"
max_bytes = "600GB"

[storage.local_temp]                  # DuckDB temporary directories live here (EXD-3.1)
path = "/var/lib/accipiter/tmp"
max_bytes = "100GB"

[storage]
owner_digest_key = "secret:accipiter_owner_digest_key"   # OPS-2.14a, from 0.6.0

[secrets]
directory = "/run/secrets/accipiter"

[deployment]
expected_replicas = 2                 # OPS-3.1
closed_sessions_poll_seconds = 5

[telemetry]
otlp_endpoint = "https://otel.example.com:4318"
```

## Codes

| Code | Rule | Class |
|---|---|---|
| `ACC_OPS_STORAGE_UNAVAILABLE` | OPS-2 | `unavailable` |
| `ACC_OPS_STORAGE_FULL` | OPS-2.6 | `unavailable` |
| `ACC_OPS_SEALS_NOT_SEPARATE` | OPS-2.1 | Does not start |
| `ACC_OPS_CONDITIONAL_WRITE_UNSUPPORTED` | OPS-2.3 | Does not start |
| `ACC_OPS_LOCAL_PLACE_SHARED` | OPS-2.9 | Does not start |

## Test cases

| # | Case | Expected result | Rule |
|---|---|---|---|
| 1 | Seals and audit log in the same bucket | Accipiter does not start | OPS-2.1 |
| 2 | Attempt to delete a seal with Accipiter's credentials | Rejected by the store | OPS-2.2 |
| 3 | Two replicas activate different models at once | One wins; the other gets a conflict | OPS-2.3 |
| 4 | Two replicas claim the same job | Only one runs it | OPS-2.3 |
| 5 | Direct read of any object with data | Unreadable | OPS-2.4 |
| 6 | Work place at 100 % | New jobs fail; immediate queries continue | OPS-2.6 |
| 7 | Ticket closed on one replica, used on another | Rejected within 5 s at most | OPS-3.3 |
| 8 | A closed-session object whose `expires_at` has passed | Ignored and deleted at the next poll | OPS-2.5 |
| 9 | Durable at `file:///data/a`, seals at `file:///data/a/seals` | Accipiter does not start, `ACC_OPS_SEALS_NOT_SEPARATE` | OPS-2.8 |
| 10 | A local durable place with `expected_replicas = 2` | Accipiter does not start, `ACC_OPS_LOCAL_PLACE_SHARED` | OPS-2.9 |
| 11 | A second replica started on the same local directories | It does not start, `ACC_OPS_LOCAL_PLACE_SHARED`; the first keeps serving | OPS-2.9 |
| 12 | The replica is killed and started again | It starts: the lock ended with the process | OPS-2.9 |
| 13 | Two writes "only if absent" of the same name at once, in one replica | One succeeds; the other is rejected; the file holds the bytes of the first | OPS-2.10 |
| 14 | The process is killed during a write | No partial file under the name; the record is not confirmed | OPS-2.10 |
| 15 | Another program tries to overwrite a seal file | Refused by the operating system; on Linux without the capability, refused for every user but the owner | OPS-2.11 |
| 16 | A seal file deleted, with `[storage.seals_copy]` declared | `broken`, `seal_copy_missing` naming that seal; the other checks read it from the copy and pass | OPS-2.12, AUD-8.3a |
| 17 | The copy place unavailable for 10 minutes | Alarm `seal_copy_failed`; serving and sealing continue; the missing copies are written when it returns, and the alarm closes | OPS-2.12 |
| 17a | `[storage.seals_copy]` with the credentials of the seals place | Accipiter does not start, `ACC_OPS_SEALS_NOT_SEPARATE` | OPS-2.12 |
| 18 | Local seals place without a copy | Status says `local_only`, and the start-up log says what that protects | OPS-2.13 |
| 19 | A local durable place and no `deployment.expected_replicas` | Before 0.6.0, `ACC_OPS_LOCAL_PLACE_SHARED`; from 0.6.0 it counts as 1 and Accipiter starts | OPS-2.9, ADM-10.12 |
| 20 | Durable at `file:///data/a`, work at `file:///data/a/work` | Accipiter does not start, `ACC_ADM_CONFIG_INVALID` | OPS-2.8 |
| 21 | A receipt kept by 0.5.0 (unkeyed digest), read by its owner on 0.6.0 | Delivered; the object is not rewritten | OPS-2.14b |
| 22 | A receipt whose digest is in the keyed form, read by its owner and by another identity | Delivered to the owner; the other gets `ACC_RCP_NOT_FOUND` | OPS-2.14, OPS-2.14b |
| 23 | A configuration without `storage.owner_digest_key` | Invalid: `storage.owner_digest_key: required` | OPS-2.14a |
| 24 | `storage.owner_digest_key` with the same 32 bytes as `audit.sealed_key` | Accipiter does not start, `ACC_OPS_KEY_REUSED` | OPS-2.14a |
| 25 | A receipt written by 0.6.0 | Its owner line is 64 lowercase hexadecimal characters (unkeyed form) | OPS-2.14c |
| 26 | A receipt whose owner line is in the keyed form, read on 0.6.0 by its owner | Delivered | OPS-2.14b, OPS-2.14c |
| 27 | The durable place after receipts were kept | No object holds an issuer identifier or a subject in clear, nor the owner digest key | OPS-2.14, OPS-2.14a |

## Open verification

- Object lock against change and deletion for the seals place: depends on the company's object store product.
- Latency of confirming the start audit record in object storage: measured in 0.5.0. If it exceeds the targets of OPS-7, the audit log needs another store.
