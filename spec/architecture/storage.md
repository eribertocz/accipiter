# Storage

## Purpose

Where Accipiter keeps what it stores, the properties each place must have, and what follows from
having no shared in-memory state server.

## Depends on

[`secrets-and-keys.md`](secrets-and-keys.md), [`../behavior/audit/chain-and-seals.md`](../behavior/audit/chain-and-seals.md) (AUD-7.3),
[`../behavior/limits/basic.md`](../behavior/limits/basic.md) (LIM-4.5), [`../behavior/session/tickets.md`](../behavior/session/tickets.md) (SES-7.2, SES-7.3).

## OPS-2 Storage places

Everything Accipiter stores lives in S3-compatible object storage inside the company's
infrastructure, accessed with Accipiter's own S3 client (TEC-4.3, decision 0063).
From 0.5.0, an installation with a single replica may use a local directory for each place instead
(decision 0111); its rules are written when 0.5.0 is planned.

| Place | Content | Required properties |
|---|---|---|
| **Durable** | Audit log, receipts, registered models, active model and its history, list of adopted publications (SES-6.6), warm plan, withdrawal and revocation marks, public history of the receipt and ticket signing keys (RCP-4.3, SES-2.9) | No automatic expiry; backed up; conditional writes |
| **Seals** | Seals of the audit log | Another bucket and other credentials; append only; locked against change and deletion |
| **Work** | Shared cache tier, job queue and results, exports, list of closed session tickets | Automatic expiry; disposable |
| **Secrets** | Private keys and credentials | Read only for Accipiter; each component reads only its own |
| **Local temporary disk** | DuckDB temporary directories and slow-client spools | Deleted at the end of each request and at start-up |

- **OPS-2.1.** Each place is declared separately in the configuration, with its own credentials. The audit log lives in the durable place and its seals in the seals place; there is no other key for them. The DuckDB temporary directories live under `storage.local_temp.path`. Every `s3://` place is reached through `[storage.s3]`: `endpoint` (an HTTPS address; HTTP only in development mode), `region`, and `path_style` (`true` for path-style addressing). The seals place MUST NOT share a bucket or credentials with any other (AUD-7.3).
- **OPS-2.2.** Accipiter's credentials on each place carry the least permission: on seals, append and read; on durable, append and read, without delete except for the expiry process, which uses a different credential; on work, read, write and delete, because Accipiter applies the expiry there (OPS-2.5). **In 0.3.0** the credentials are configured by the deployment; Accipiter's side is that its store interface offers no deletion and every write is conditional (OPS-2.3), so it sends the store only reads and conditional writes, and a second write at an existing key is rejected by the store. The test with a credential restricted to append and read on the store of TST-3 enters with the expiry process. From 0.4.0 the store interface of the work place also offers deletion; that of the durable place still offers none.
- **OPS-2.3.** **Conditional writes.** What changes and must be unique (the active model, the claim of a job from the queue) is written with the store's conditional write ("only if absent" or "only if unchanged"). Two replicas cannot activate two different models or claim the same job. On S3 it is the header `If-None-Match: *` for "only if absent" and `If-Match: <ETag>` for "only if unchanged". At start-up Accipiter checks that the store honors it (it creates the same test object twice and expects the second to be rejected). The test object is `_accipiter/probes/<UUIDv7>` in the durable store, created at each start-up and not deleted: the durable store offers no deletion. Without it, Accipiter does not start, with `ACC_OPS_CONDITIONAL_WRITE_UNSUPPORTED`.
- **OPS-2.4.** Every object with business data is encrypted by Accipiter before it is written (CCH-4, JOB-1.4, AUD-5), in addition to any encryption the store offers.
- **OPS-2.5.** Everything in the work place has an expiry, applied by Accipiter and also by an expiry rule of the store itself, as a second barrier. Accipiter applies it by treating an object past its expiry as absent and deleting it when it finds it; the rule of each kind of object says when that is (for closed sessions, SES-7.2). A deletion that fails is not an error of any request: the object stays ignored and the deletion is attempted again the next time it is found. The expiry rule of the store is configured by the deployment, and for each prefix it MUST NOT be shorter than the longest life Accipiter gives an object there: for `closed-sessions/`, `sessions.max_duration_seconds`, because a closed-session object removed before the ticket expires would let that ticket be accepted again. **In 0.3.0** Accipiter writes nothing to the work place: no object appears there.
- **OPS-2.6.** Each place has a declared size cap (`max_bytes`, the seals place included). At 80 % the alarm `storage_near_full` is raised; at 100 % new writes fail with the code of their own file and what is already stored is untouched.
- **OPS-2.7.** Nothing is stored outside the declared places, and nothing leaves the company's infrastructure.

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

[storage.work]
url = "s3://accipiter-work"
credentials = "secret:storage_work"
max_bytes = "600GB"

[storage.local_temp]                  # DuckDB temporary directories live here (EXD-3.1)
path = "/var/lib/accipiter/tmp"
max_bytes = "100GB"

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

## Open verification

- Object lock against change and deletion for the seals place: depends on the company's object store product.
- Latency of confirming the start audit record in object storage: measured in 0.5.0. If it exceeds the targets of OPS-7, the audit log needs another store.
