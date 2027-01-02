# Install Accipiter

This guide installs one replica of Accipiter, checks it, upgrades it from the previous minor
version and removes it. It is kept true for the version on `main` and checked against it before
each tag (CIN-4.6). Each step names the rule it relies on; the rules are in [`spec/`](../spec/README.md).

The examples use version `0.10.0` on Linux x86-64, and invented names and addresses. Replace them
with yours. A release brings the same programs in two forms: an archive for each platform, which
this guide follows, and a [container image](#the-container-image) for Linux x86-64.

## 1. Download and verify a release

Download from the release page the archive of your platform,
`accipiter-<version>-<platform>.tar.gz` (`.zip` on Windows), and verify it as
[`verify-a-release.md`](verify-a-release.md) explains (CIN-4.5). Do not install a file that fails.

The archive holds, at its root, `accipiter` and `accipiter-worker` (`accipiter.exe` and
`accipiter-worker.exe` on Windows), `LICENSE` and `NOTICES` (CIN-4.8). Keep the two programs in the
same directory: `accipiter serve` starts its worker processes from the program `accipiter-worker`
next to itself; without it, it prints `ACC_INTERNAL: the accipiter-worker binary is missing` and
exits 1.

```sh
mkdir -p /opt/accipiter
tar -xzf accipiter-0.10.0-linux-x86-64.tar.gz -C /opt/accipiter
```

What the programs need from the system (CIN-4.8):

- **Linux:** the GNU C library 2.34 or later, as in Ubuntu 22.04, Debian 12 and Red Hat Enterprise
  Linux 9, and the certificate authorities of the system, usually the package `ca-certificates`. The
  signed extensions of DuckDB that a worker process loads (EXD-2.4) also use `libstdc++.so.6` and
  `libgcc_s.so.1`, which those systems bring.
- **macOS:** macOS 14 or later.
- **Windows:** no library that Windows does not bring.

`/opt/accipiter/accipiter --version` prints `accipiter 0.10.0` and needs no configuration (ADM-10.1).

## 2. Write the configuration

The configuration lives in TOML files (ADM-2.1). Secrets never go in them: a key that holds a
secret names it with `secret:<name>`, and Accipiter reads it from the file `<name>` of the
secrets directory (ADM-2.2, OPS-4.1). This is a small configuration for a production replica with
its places in an object store. From 0.6.0 many of its keys have a default, among them
`business_time_zone`, `audit.retention_days` and `[limits.defaults]`; the list is in
[ADM-10](../spec/behavior/admin/delivery.md#defaults), and the start log names the values it took
for the first two (ADM-10.12). They are written here because the company should choose them.

```toml
environment = "production"
business_time_zone = "America/La_Paz"

[identity]
resource = "https://accipiter.company.example"

[[identity.issuers]]
id = "company"
issuer = "https://login.company.example/realms/internal"
user_type = "internal"
lane = "screen"
advertise = true
max_scopes = ["accipiter:query"]

[doors.api]
enabled = true
listen = "10.0.0.5:8443"

[doors.api.tls]
mode = "upstream"

[secrets]
directory = "/run/secrets/accipiter"

[storage.s3]
endpoint = "https://s3.company.example"
region = "us-east-1"

[storage.durable]
url = "s3://accipiter-durable"
credentials = "secret:storage_durable"
max_bytes = "200GB"

[storage.seals]
url = "s3://accipiter-seals"
credentials = "secret:storage_seals"
max_bytes = "20GB"

[storage.work]
url = "s3://accipiter-work"
credentials = "secret:storage_work"
max_bytes = "600GB"

[storage.local_temp]
path = "/var/lib/accipiter/tmp"
max_bytes = "100GB"

[storage]
owner_digest_key = "secret:accipiter_owner_digest_key"

[mergus]
catalog_url = "s3://mergus-catalog"
credentials = "secret:mergus_catalog_read"
environment = "prod"

[receipts]
signing_key = "secret:accipiter_receipt_key"

[sessions]
signing_key = "secret:accipiter_session_key"

[audit]
retention_days = 1825
sealed_key = "secret:accipiter_audit_master_key"
seal_signing_key = "secret:accipiter_audit_seal_key"

[limits.defaults]
timeout_seconds = 30
max_rows = 1000000
max_result_bytes = "512MB"
requests_per_minute = 120
concurrent_requests = 8
workers = 4
worker_memory = "4GB"
worker_threads = 4
worker_temp = "8GB"
```

What it declares:

- **Identity.** `identity.resource` is the address clients see. Each issuer names the identity
  provider whose access tokens are accepted (IDN-2). Turn on `scopes_in_both_claims`, with a
  `scope_claim` other than `scope`, when the provider lists in that claim what the person may have
  and in `scope` what was asked for the token: only the scopes in both are granted (IDN-6.2a).
- **The API door.** `doors.api.enabled` is `false` unless configured (API-1.4). With
  `doors.api.tls.mode = "upstream"`, equipment in front of Accipiter terminates TLS, and
  Accipiter listens only on the interface of `doors.api.listen` (API-2.2). To let Accipiter
  encrypt the connections itself, see
  [Direct TLS instead of `upstream`](#direct-tls-instead-of-upstream). Without either declaration
  there is no unencrypted mode, except for
  [a trial on one computer](#a-trial-on-one-computer) (API-2.2, API-2.2a).
- **Storage.** Each place is declared on its own, with its own credentials, and reached through
  `[storage.s3]` (OPS-2.1). The seals place uses another bucket and other credentials than every
  other place (OPS-2.1). Each place has a size cap, `max_bytes` (OPS-2.6). The local temporary
  disk is the directory `storage.local_temp.path` (OPS-2.1). The temporary files of the engine
  live there, and Accipiter cannot encrypt them: put that directory on an encrypted local volume
  (the disk encryption of the system) or in memory (`tmpfs` on Linux) (EXD-3.5). Do not mount it
  with `noexec`: a worker process loads the signed extensions of DuckDB from there (EXD-3.5a).
- **Owner digest key.** From 0.6.0, `storage.owner_digest_key` names the key under which the
  durable place records the owner of a kept receipt and of a request status, so that it never
  holds the identity in clear (OPS-2.14, OPS-2.14a). A configuration without it is invalid.
- **Mergus.** Where the catalog of published data is read, and from which environment (ADM-2.9).
  From 0.7.0, in place of `catalog_url`, `location` takes the same value as the `location` of
  `[gold]` in Mergus: the catalog is then read from `catalog/` under it. Give one of the two
  (ADM-10.14).

The discover functions work without any key. From 0.7.0 the optional section `[discover]` changes
their limits (DIS-1.9); these are the defaults, and a value out of its range stops the start:

```toml
[discover]
search_max_chars = 200                # 1 to 1000: characters of a search
search_page_size = 50                 # 1 to 500: results of a page
values_max = 1000                     # 1 to 10000: values of a field in one answer
value_search_max_distinct = 10000     # 1 to 100000: different values of a field searched by value
value_search_max_matches = 20         # 1 to 100: values found that one search delivers
value_search_fields = []              # the fields searched by value, as the catalog writes them
```

From 0.8.0 the optional section `[cache]` keeps results in the memory of each replica, so that a
question asked again with the same permissions over the same data is not executed again. Without
the section, or with `enabled = false`, nothing is stored (CCH-1.7). A value out of its range stops
the start (CCH-11.1):

```toml
[cache]
enabled = true
max_entry_bytes = 67108864            # 1 MiB to 1 GiB, at most memory.max_bytes: one result

[cache.memory]
max_bytes = 2147483648                # mandatory, from 64 MiB: all the results of a replica
```

`cache.memory.max_bytes` is memory of the main process, added to what it takes without a cache
and to that of the worker processes: size the machine for the sum. Entries leave only for space,
those of data no longer published first (CCH-5). The memory is not encrypted and is never written
to disk (CCH-4.5).

The optional section `[cache.shared]` adds a tier that all the replicas share, in the work place:
what one replica computed, the others find, also after a restart (CCH-3.2). With one replica and
a local work place it is a directory of the computer.

```toml
[cache.shared]
max_bytes = 53687091200               # mandatory, from 64 MiB, at most 80 % of storage.work.max_bytes
max_entries = 100000                  # 1000 to 1000000
lookup_timeout_ms = 50                # 1 to 1000: the wait for the store to begin to answer
read_timeout_ms = 2000                # 100 to 30000: the wait for a complete result
encryption_key = "secret:accipiter_cache_key"  # mandatory, unlike every other key
```

Every replica has the same `encryption_key`, which encrypts each result with AES-256-GCM
(CCH-4). After the key changes, the earlier results are not read again and leave by themselves
(CCH-4.4). A result that was altered is removed, is never delivered, and leaves a
`security` record and the alarm `cache_entry_corrupt`, once even when the store does not remove it.

The tier never makes a request fail: a store that is down or slower than the two limits is as if
the result were not there, and after five failures in a row a replica does not ask it for 30
seconds (CCH-3.5a). It counts them in `accipiter_cache_shared_failures_total`, and records
`ACC_CCH_SHARED_UNAVAILABLE` once when it stops asking and once when it asks again. Reading and
writing it takes memory of `cache.memory.max_bytes`.

Every ten minutes one of the replicas lists the tier and removes the oldest results until 90 % of
`max_bytes` and of `max_entries` remain; between two passes the tier may take more (CCH-5.4). Over
100 000 results that is about a hundred requests to list and one for each result removed. A
result that would take the work place over 80 % of its own maximum is not written, so that closed
sessions keep their room (CCH-5.4b). The credentials of the work place need to read, write, list and delete.

With or without the section, identical requests that arrive at once on one replica share one
execution (REC-9). To share it, a replica holds the result of each execution, of at most 64 MiB,
while it runs and is delivered. **A query that nobody shares takes that memory too.** Without the
section it is at most 256 MiB for all of them together: count it when you size the machine. With the section it is part of `cache.memory.max_bytes`.

The metrics `accipiter_cache_hits_total` and `accipiter_cache_misses_total` tell whether it is
worth its memory, and `accipiter_cache_evictions_total` with the reason `space` whether it is too
small (CCH-9).

A publication that Mergus withdraws leaves the cache by itself: with each read of the pointer
(`sessions.publication_poll_seconds`) a replica reads the publications withdrawn, and never again
uses a result computed from the versions they introduced (CCH-6). With or without the cache, it
stops offering a withdrawn publication: until the pointer names another, a question without a
session answers `ACC_REC_NO_DATA_PUBLICATION` and the alarm `publication_withdrawn` is raised; a
session over it answers `ACC_SES_PUBLICATION_WITHDRAWN` until it is renewed (SES-6.8). A Mergus
catalog whose folder `withdrawn` cannot be listed adopts nothing new. For anything else, such as
data corrected in place, an administrator with the scope `accipiter:admin` has two functions (CCH-7,
CCH-10):

- `GET /v1/admin/cache` says what the cache of the replica that answers holds, the last purge it
  knows, and what the last pass left in the shared tier.
- `POST /v1/admin/cache/purge` purges everything, `{"range": "all"}`; a table,
  `{"range": "table", "table": "sales"}`, with its name in the manifest; or what a publication
  introduced, `{"range": "publication", "manifest_id": "…"}`. A table whose name the publication
  in use does not have is purged too, and the answer says so with `"table_in_publication": false`:
  check the name.

A purge holds at once on the replica that answers, and on the others within
`effective_everywhere_in_seconds` of the answer, twice the interval of the reads. Both functions
are in the audit log. Each purge writes a small object under `cache-marks/` of the durable place,
also with the cache off: never delete them, and keep them in the backups.

Both reach the shared tier too: a result there that a purge or a withdrawal covers is not used, and
is removed when a replica finds it or when its age or the size of the tier takes it out (CCH-6.1,
CCH-7.4).

A replica that cannot read the withdrawals or the purges for two intervals executes every question
until it can: the cache never answers with what it cannot confirm (CCH-6.3a, CCH-7.4b). It warns
in its log when that begins and says when it ends.

### The MCP door, for assistants

From 0.10.0 an assistant (an AI agent, such as those of an editor or a chat application) can ask
Accipiter by itself, over the Model Context Protocol `2026-07-28`. This door is off until you turn it
on, and has a port and an address of its own (MCP-1.5, MCP-2.4a). It needs the API door on:

```toml
[doors.mcp]
enabled = true
resource = "https://accipiter.company.example:8444/mcp"   # the address the assistants use
listen = "10.0.0.5:8444"
```

- **`resource`** is the address that you give to the assistants, `https://<host>[:<port>]/mcp`. It is
  mandatory and other than `identity.resource`. An assistant refuses a server that names another
  address than the one it uses, so write the public one, that of the equipment in front if there is
  any.
- **The equipment in front**, if there is any, forwards three paths of that address to this door:
  `/mcp`, and the two where an assistant learns which provider gives its token,
  `/.well-known/oauth-protected-resource/mcp` and `/.well-known/oauth-protected-resource` (MCP-2.4a).
- **TLS** is that of the API door. To give this door another certificate, or another mode, add
  `[doors.mcp.tls]` with the keys of
  [`[doors.api.tls]`](#direct-tls-instead-of-upstream) (MCP-2.1).
- **`allowed_origins`** is empty by default, and then a request from a web page is refused. Add the
  origin of a web application only if it calls this door from the browser (MCP-2.5).
- In [a trial on one computer](#a-trial-on-one-computer), `resource` is
  `http://localhost:<port>/mcp` with the port of this door.

**The version of the protocol.** This door speaks `2026-07-28` and no other (MCP-2.2). An assistant
that only knows an earlier one cannot use it: its first request, `initialize`, is answered with the
status 400 and the error `-32602`, `Invalid params`, and one that names another version as this one
asks for it, with the error `-32022`, `Unsupported protocol version`, whose `data.supported` says
`2026-07-28`. Before you choose an assistant, check that it speaks that version.

These keys are optional; the values are the defaults:

```toml
[doors.mcp]
inline_max_rows = 500                 # 1 to 10000: rows that `query` delivers
inline_max_bytes = "256KB"            # 1 KiB to 8 MiB
tools_ttl_seconds = 3600              # 0 to 86400: how long an assistant may keep the list of tools
```

**The audience of its tokens.** Each request carries an access token of the person who asks, from the
same issuers as the API door. The audience (`aud`) of the token has to be the `resource` of this door:
a token for the API door is not valid here, nor one of this door there (MCP-2.4b). How to have the
identity provider write it:

| Provider | What to do |
|---|---|
| Keycloak | In the client of the assistant, or in a client scope that it has by default, add a mapper of the type *Audience*, with the `resource` of this door as *Included Custom Audience*, and turn on *Add to access token* |
| Ory Hydra | Add the `resource` of this door to the list `audience` of the client of the assistant. The assistant asks for its token with the parameter `audience` and that same value |
| Another that lets you choose the audience of an access token | Use the `resource` of this door, character by character |
| One that writes an identifier of its own in `aud` | Write that identifier in `expected_audience` of its issuer (IDN-2.2). It is then the audience at every door, so a token of that issuer is valid at both |

A token bound to a key with DPoP is not valid at this door, whatever its issuer (IDN-10.4). If the
issuer of the assistant has `sender_constraint = "dpop"`, no token of it opens this door: the
assistant needs another issuer, without that key.

The token also needs the scopes of what the assistant may do: `accipiter:discover` to find the
metrics, the fields and their values, and `accipiter:query` to ask. Both have to be in `max_scopes`
of the issuer. `accipiter identity explain` says whether a token is valid and at which door.

**What an assistant can do**, always with the permissions of the person whose token it carries, never
more: see what the catalog offers to that person, search it, see which values a field has, ask a
question with the metrics or in SQL, open a session to keep its questions on the same data, and
retrieve, verify and compare its receipts. The rows, the filters and the masks are those of the same
question at the API door, and each one is recorded in the audit log.

**What it cannot do**, whatever its token says (MCP-1.2):

- change the model, the data, the configuration or the cache, read the audit log, or see how a query
  runs. This door has no tool for any of them;
- receive a result over `inline_max_rows` or `inline_max_bytes`. It gets the number of rows, the
  columns and the receipt, and no row, so that it never takes a part for the whole (MCP-4.4). It can
  narrow its question or summarize; the complete result is at the API door;
- leave the people of the company waiting: its requests go to the lane `agents`, or to `external` for
  an issuer of that lane, each with worker processes of its own (MCP-1.4). The next part says how to
  size it.

The texts of the model and of the data reach the assistant marked as data and not as instructions
(MCP-5). Accipiter cannot make an assistant respect that mark: choose assistants that ask before
they act with other tools on what they have read.

### Lanes, daily quotas and memory

From 0.9.0 the requests are split into **lanes**, each with worker processes and limits of its own,
so that an assistant that asks a lot never leaves people waiting (LIM-2). Nothing has to be
declared: without a table of its own, a lane takes its limits from `[limits.defaults]` (LIM-2.4a).

| Lane | Who uses it | Its worker processes |
|---|---|---|
| `screen` | People of the company | `workers` of `[limits.defaults]` |
| `external` | People of other companies: an issuer with `user_type = "external"` or `lane = "external"` | 1, only if an issuer uses it |
| `background` | The [jobs](#jobs-queries-in-the-background) of everybody | 1, only with the section `[jobs]` |
| `agents` | Assistants and programs: whoever uses the MCP door, the clients of `agent_clients` and `machine_clients`, and an issuer with `user_type = "machine"` or `lane = "agents"` | 1, only if the MCP door is on or an issuer uses it |

**To give a lane to an assistant** that uses the API door, name its client in the issuer that signs
its tokens. The client is the one the identity provider gives the assistant, not a person: whoever
asks through it keeps their own permissions, and only the lane changes (LIM-2.2a).

```toml
[[identity.issuers]]
id = "company"
# … the keys of section 2 …
agent_clients = ["company-assistant"]

[limits.lanes.agents]
workers = 2
worker_memory = "2GB"
daily_quota_seconds = 1800
```

**`daily_quota_seconds`** is how many seconds of work each user of the lane may take from the worker
processes in a day, in all the replicas together (LIM-4.4). Without the key there is no quota.
Only the time of a query counts, not its wait nor an answer that comes from the cache. The day
starts at midnight in `business_time_zone`. Once the quota is spent, every request of that user in
that lane answers `ACC_LIM_QUOTA` with the seconds left until midnight, except
`GET /v1/capabilities`, which still says what they have used. The replicas tell one
another what was spent through the work place, every 30 seconds; if it does not answer, each one
goes on with what it knows (LIM-4.5).

**One user or one issuer can have other limits**, higher or lower (LIM-4.6). An entry with `subject`
is for one user; without it, for every user of the issuer:

```toml
[[limits.overrides]]
issuer = "company"
subject = "7c1f"          # the claim `sub` of the user; optional
lane = "agents"           # optional: without it, every lane
requests_per_minute = 300
daily_quota_seconds = 3600
```

**With several replicas**, set `deployment.expected_replicas` to how many there are. Each one admits
its part of `requests_per_minute` and of `concurrent_requests`: with 2 replicas and 120 requests per
minute, each admits 60 (LIM-4.5). The quota is not split. Each user reads their own limits and what
they have used in `GET /v1/capabilities` (LIM-11.1).

**To choose the memory**, add up what one replica can take, and compare it with the memory of its
machine (LIM-2.6):

1. For each lane in use, `workers` × `worker_memory`.
2. `limits.main_process_reserve`, 1 GB by default: what the main process takes.
3. `cache.memory.max_bytes`, if the cache is on.

With 4 processes of 4 GB in `screen`, 2 of 2 GB in `agents`, the reserve and a cache of 2 GB, the sum
is 23 GB: a machine of 32 GB leaves room for the system. If the sum is too high, lower `workers`
first: fewer queries run at once and the others wait their turn. Lower `worker_memory` only if your
queries are small, because a query that does not fit in it fails. To have Accipiter check the sum,
write the memory it may take in `total_memory_budget`; over it, the replica does not start and says
`ACC_LIM_MEMORY_BUDGET`. Without the key, the sum is in the line `memory of the worker processes…`
at the start.

```toml
[limits]
total_memory_budget = "28GB"
```

### Jobs: queries in the background

A query that takes longer than its lane allows can run as a **job**: the client creates it, follows
it and collects its result later (JOB-1). Jobs are off until the configuration has the section
`[jobs]`. Without it nothing is stored, no process starts, and creating a job answers
`ACC_JOB_NOT_ENABLED` (JOB-1.6).

```toml
[jobs]
encryption_key = "secret:accipiter_jobs_key"  # mandatory, unlike every other key
max_stored_bytes_per_user = "1GB"     # mandatory: the results that one user keeps
max_stored_bytes_total = "20GB"       # mandatory, at most 80 % of storage.work.max_bytes, less cache.shared.max_bytes
result_ttl_seconds = 86400            # 60 to 604800: how long a result is kept
max_concurrent_per_user = 4           # 1 to 100: jobs of a user that run at once; the others wait
requeue_on_interruption = 1           # 0 to 5: how many times a job goes back to the queue
status_wait_max_seconds = 30          # 1 to 60: the longest wait of `Prefer: wait`

[limits.lanes.background]             # optional: the processes that run the jobs
workers = 1
timeout_seconds = 1800
```

- **Memory.** With the section a replica starts the processes of the lane `background`, one unless
  the table says more. Count them when you [choose the memory](#lanes-daily-quotas-and-memory).
- **The results** wait in the work place, in parts, each encrypted with `encryption_key`, which is
  the same in every replica. Nothing there says who asked, what, nor a value (JOB-1.4a). After the
  key changes, the jobs kept before cannot be read: change it when nobody waits for one.
- **Who may use them.** Creating a job needs the scopes `accipiter:query` and
  `accipiter:background`; following, cancelling and collecting one needs `accipiter:query`
  (JOB-4.1). Whoever collects a result gets it with the permissions they have then: a role taken
  away since leaves them with nothing (JOB-3.2).
- **Several replicas** share the jobs through the work place. When one stops or goes down, another
  runs its jobs again (JOB-2.3).

A client creates a job with `POST /v1/jobs`, whose body is that of `POST /v1/query`, and reads its
state with `GET /v1/jobs/<job_id>`; with the header `Prefer: wait=30` the answer waits until the
state changes. `GET /v1/jobs/<job_id>/result` gives the result, as many times as asked until it
expires, and `DELETE /v1/jobs/<job_id>` cancels it. A query with `"allow_background": true` that
reaches the time limit of its lane answers 202 with the job it goes on as, instead of an error
(REC-8.4). `GET /v1/capabilities` tells who has the scope `accipiter:background` the limits of its
jobs and what it uses of them (DIS-7.1).

### Exports, pages and batches

The three keep their results as the jobs do, so they need the section `[jobs]`, and what they take
counts in its two quotas. Without the section they answer `ACC_JOB_NOT_ENABLED`.

```toml
[jobs.exports]                        # optional, as every key of it
formats = ["parquet", "arrow"]        # the formats that are offered
max_rows = 100000000                  # never above those of the lane `background`
max_bytes = "8GB"                     # the same: each is that of the lane when the lane has less
file_ttl_seconds = 86400              # 60 to 604800: how long a file is kept

[jobs.pages]                          # optional, as every key of it
max_page_rows = 10000                 # 1 to 100000: the most rows of a page
idle_ttl_seconds = 1800               # from 60: how long a set is kept since its last page
max_ttl_seconds = 14400               # at most jobs.result_ttl_seconds: since it was created

[doors.api]
batch_max_requests = 50               # 1 to 200: the most requests of a batch
batch_result_ttl_seconds = 300        # 60 to 3600: how long the result of each one is kept
```

- **Exports.** `POST /v1/exports` with `{"request": …, "format": "parquet"}` creates one, and needs
  the scopes `accipiter:query` and `accipiter:export`. `GET /v1/exports/<job_id>` gives its state,
  and `GET /v1/exports/<job_id>/file` the file, always with the token of who created it: there are
  no links that work without one (JOB-5.4). The file holds its receipt, so that
  `accipiter receipt verify --keys keys.json --result result.parquet` checks the signature and the
  fingerprint of the rows with nothing else (RCP-7.4). Parquet cannot hold a column of type
  `interval`: that export ends with `ACC_JOB_EXPORT_FORMAT`, and the one to `arrow` works
  (JOB-5.2b).
- **Pages.** `POST /v1/pages` with `{"request": …, "page_rows": 1000}` computes a result once, and
  `GET /v1/pages/<job_id>/<n>` gives each page of it, from 1. What Mergus publishes in between
  changes none of them (JOB-6.1).
- **Batches.** `POST /v1/batch` with `{"requests": [ … ]}` and a session ticket takes the questions
  of a dashboard in one call and answers one `request_id` for each. Each result is at
  `GET /v1/requests/<request_id>/result`, in any replica, and waits there until it is ready. Every
  request counts in the requests per minute of the user, and they run as its simultaneous requests
  allow (API-5.1a).

These keys of `[doors.api]` are optional:

```toml
[doors.api]
buffer_before_first_byte = "8MB"      # 64KB to 64MB: what is held of a result before it starts to leave
request_status_ttl_seconds = 900      # 60 to 86400: how long the status of an ended request is kept
```

Until the first byte of a result leaves, a query that fails answers with its error, and one that
reaches its time limit can become a job. A larger `buffer_before_first_byte` leaves more time for both,
and takes that memory for each answer that is being sent.

The header `Idempotency-Key`, or the field `idempotency_key`, lets a client send a request again
without starting it twice (REC-10). This needs no section. What the second one gets depends on the
first (REC-10.3a):

- **It still runs:** the second shares its execution. On another replica it waits until the first
  ends, at most the time limit of its lane, and then goes on as a new request.
- **It became a job:** the second gets that job.
- **It was a query that ended:** the second runs as a new request, with its own receipt. The cache
  normally answers it.
- **It failed or was cancelled:** its key is free, and the second runs as a new request.

The same key with another request answers `ACC_REC_IDEMPOTENCY_CONFLICT` (REC-10.4). A key is kept for
24 hours.

### Protecting the seals: a copy and time stamps

Two optional sections make the seals of the audit log harder to rewrite unseen.

```toml
[storage.seals_copy]                  # recommended with a local seals place (OPS-2.12)
url = "/mnt/backup/accipiter-seals"
max_bytes = "20GB"

[[audit.timestamps]]                  # at most two, best run by two organizations (AUD-7.5)
name = "tsa-a"
url = "https://tsa-a.example/tsr"
certificate = "secret:tsa_a_certificate"
```

- **The copy** (`[storage.seals_copy]`) is a second place: a directory on another
  disk, by its absolute path from 0.10.0 or its `file://` address (ADM-10.15), or an `s3://` bucket
  with its own `credentials`, never those, nor the bucket or the directory, of another place;
  otherwise Accipiter does not start, `ACC_OPS_SEALS_NOT_SEPARATE`
  (OPS-2.12). After each seal, Accipiter writes the same bytes under the same name to the copy,
  and the next seal copies whatever is missing. A copy that fails raises the alarm
  `seal_copy_failed`; it never stops serving nor delays a seal. Verification compares each seal
  with its copy (`seal_copy_mismatch`, `seal_copy_missing`), and a seal deleted from the seals
  place is still read from the copy. With a local seals place, the start-up log states
  `local_with_copy` instead of `local_only` (OPS-2.13).
- **Time stamps** (`[[audit.timestamps]]`) come from RFC 3161 services. After each seal,
  Accipiter sends each service only the SHA-256 of the seal and a nonce (OPS-2.7), checks the
  response with the certificate you pin in `certificate` (RSA, or ECDSA on P-256 or P-384; no
  chain is built), and stores it beside the seal as `seals/<seal number>.<name>.tsr`, in the
  seals place and in its copy (AUD-7.5, AUD-7.7). A service that fails or answers a response
  that does not pass the checks raises the alarm `seal_timestamp_failed`, and every seal of the
  last 24 hours without its time stamp is asked for again at each seal (AUD-7.8). `name` is 1 to
  64 characters among `a`–`z`, `0`–`9`, `_` and `-`, different for each service; `url` is
  `https://` (AUD-7.5). Verification lists the invalid and missing time stamps in `timestamps`
  without changing its answer, and `accipiter audit verify` prints them as `timestamp_invalid`
  and `timestamp_missing` lines (AUD-8.3a, AUD-8.4a).
- **A local seals place** is also protected by the operating system: each seal file is made
  read-only for every user; on Windows an entry of its access control list denies everyone
  writing and deleting it; on macOS the user-immutable flag is set (`chflags uchg`); on Linux the
  immutable attribute is set (`chattr +i`) when the process holds the capability
  `CAP_LINUX_IMMUTABLE`. These stop a mistake or another program, not the owner of the computer
  (OPS-2.11).

### Direct TLS instead of `upstream`

To let Accipiter encrypt the connections itself, declare `mode = "direct"` with the certificate
chain and the private key in place of `mode = "upstream"` (API-2.2). Both keys are required with
`direct` and not read with `upstream` (ADM-2.9):

```toml
[doors.api.tls]
mode = "direct"
certificate = "/etc/accipiter/tls/cert.pem"
private_key = "secret:accipiter_tls_key"
```

`certificate` is a file of one or more PEM certificates, the server certificate first. It is not
a secret and stays outside the secrets directory. `private_key` names the secret of the private
key that matches it (API-2.2, OPS-4.1a). Accipiter then offers TLS 1.3 only, with HTTP/2 and
HTTP/1.1, and refuses earlier versions (API-2.1).

### A trial on one computer

From 0.8.0, to try Accipiter without certificates, with its clients and its identity provider on the same
computer, give it the address `http://localhost:<port>`, where `<port>` is the port of its door,
and write no `[doors.api.tls]` (API-2.2a):

```toml
[identity]
resource = "http://localhost:8443"

[[identity.issuers]]
id = "company"
issuer = "http://localhost:8445"
max_scopes = ["accipiter:query"]

[doors.api]
enabled = true
listen = "127.0.0.1:8443"
```

- The door must listen on a loopback address, and no other `http://` address is accepted (API-2.2a).
- The addresses of an issuer may use `http://` only with the host `localhost`, `127.0.0.1` or
  `[::1]`; any other host needs HTTPS (IDN-2.4c).
- Every token is checked as in any other installation. Each start writes one line of level `warn`:
  `plain HTTP on this computer only: no other computer can connect`.

**Other people need an installation with HTTPS.** On one computer nothing travels over a network.
From another computer, tokens and data would cross the network without encryption, and anyone on the
way could read them and use the tokens as their owner. That is why no other computer can connect.
To serve other people, change `identity.resource` to an `https://` address, use HTTPS for the
issuers, and declare `[doors.api.tls]` with `mode = "upstream"` or `"direct"`.

### Fields searchable by value

From 0.7.0 a user can search a value, such as `Potosí`, and learn which field holds it. Case and
accents are ignored: `potosi` finds it too (DIS-9.4b). No field is searchable by value until you
declare it (DIS-9.1):

```toml
[discover]
value_search_fields = ["GEOGRAPHY.DEPARTMENT", "GEOGRAPHY.ZONE"]
```

Write each reference exactly as the catalog writes it. How to choose them:

- **Few.** At most 20, and fewer than the requests per minute that one replica admits in the most
  limited lane. A search costs one request and one more for each declared field that the user
  sees, and each of those runs a query over the data (DIS-9.1a, DIS-9.4).
- **Text with a short list of values:** a department, a zone, a product line. A field of another
  type is left out (DIS-9.2a), and so is one with more than `discover.value_search_max_distinct`
  different values, 10 000 by default (DIS-9.3). A code, a comment or an invoice number is not a
  good choice.
- **Never a field about people.** Accipiter does not read it (DIS-9.2).

A declared field is **left out** while one of these holds, and returns by itself when it no longer
does. The server starts and serves all the same (DIS-9.2a):

| Cause | Alarm |
|---|---|
| The active model does not have it | `value_search_field_excluded` |
| Its type is not text | `value_search_field_excluded` |
| It is personal: Mergus labels one of the columns it reads (AUD-4.5) | `value_search_field_excluded` |
| The row rule of its dataset reads a personal column. That leaves out **every** field of the dataset, also those that hold no personal data (AUD-4.8) | `value_search_field_excluded` |
| It has too many different values | `value_search_field_too_large` |

The technical log names the field with each alarm. If a whole dataset is left out by its row rule,
declare the same information from another dataset, such as the dimension that lists the zones. Do
not remove the label in Mergus to make a field searchable: the label also masks its values in the
audit log.

A reference that is not `<dataset>.<field>`, or that is written twice, stops the start with
`ACC_DIS_VALUE_SEARCH_FIELD_INVALID` (DIS-9.2a).

### The secrets

The secrets directory holds one file per secret, named as the configuration names it
(OPS-4.1). Each file holds UTF-8 text, and one final line break is removed (OPS-4.1a):

| File | Read by | Content (OPS-4.1a) |
|---|---|---|
| `storage_durable` | `storage.durable.credentials` | S3 credentials: the access key id, then the secret access key, on two lines |
| `storage_seals` | `storage.seals.credentials` | S3 credentials, other than those of every other place (OPS-2.1) |
| `storage_work` | `storage.work.credentials` | S3 credentials |
| `mergus_catalog_read` | `mergus.credentials` | S3 credentials of the Mergus catalog |
| `accipiter_receipt_key` | `receipts.signing_key` | An Ed25519 private key in PKCS#8 PEM |
| `accipiter_session_key` | `sessions.signing_key` | An Ed25519 private key in PKCS#8 PEM, another key than the receipt key (OPS-4.3) |
| `accipiter_audit_master_key` | `audit.sealed_key` | 32 random bytes in base64url without padding: the master key of the sealed part of the audit log; any other length stops the start with `ACC_OPS_SECRET_INVALID` (AUD-5.2a) |
| `accipiter_audit_seal_key` | `audit.seal_signing_key` | An Ed25519 private key in PKCS#8 PEM, another key than the two above (OPS-4.3): it signs the seals of the audit log (AUD-7.2) |
| `accipiter_owner_digest_key` | `storage.owner_digest_key` | 32 random bytes in base64url without padding, another key than the master key of the audit log; any other length stops the start with `ACC_OPS_SECRET_INVALID` (OPS-2.14a, OPS-4.1a) |
| `accipiter_cache_key` | `cache.shared.encryption_key`, only with that section | 32 random bytes in base64url without padding, unlike every other key; any other length stops the start with `ACC_OPS_SECRET_INVALID` (CCH-4.1, OPS-4.1a) |
| `accipiter_jobs_key` | `jobs.encryption_key`, only with the section `[jobs]` | 32 random bytes in base64url without padding, unlike every other key; any other length stops the start with `ACC_OPS_SECRET_INVALID` (JOB-1.4a, OPS-4.1a) |
| `tsa_a_certificate` | `audit.timestamps[].certificate`, only with time stamps | One certificate in PEM (`-----BEGIN CERTIFICATE-----`): the one that signs the time stamps of that service (AUD-7.7) |
| `accipiter_tls_key` | `doors.api.tls.private_key`, only with `mode = "direct"` | One private key in PEM (PKCS#8 `-----BEGIN PRIVATE KEY-----`, or the PKCS#1 or SEC1 forms) that matches the certificate (API-2.2) |

Each use has its own key, all different (OPS-4.3). At start-up Accipiter compares the keys it
reads: two signing keys with the same public key, or two encryption keys with the same 32 bytes,
such as `storage.owner_digest_key`, `audit.sealed_key`, `cache.shared.encryption_key` and
`jobs.encryption_key`, stop it with `ACC_OPS_KEY_REUSED`,
naming the two configuration keys (OPS-4.3a, OPS-2.14a). One way to create a signing key:

```sh
openssl genpkey -algorithm ed25519 -out /run/secrets/accipiter/accipiter_receipt_key
```

One way to create the master key of the audit log, and the owner digest key the same way:

```sh
openssl rand 32 | basenc --base64url | tr -d '=\n' > /run/secrets/accipiter/accipiter_audit_master_key
openssl rand 32 | basenc --base64url | tr -d '=\n' > /run/secrets/accipiter/accipiter_owner_digest_key
openssl rand 32 | basenc --base64url | tr -d '=\n' > /run/secrets/accipiter/accipiter_cache_key
openssl rand 32 | basenc --base64url | tr -d '=\n' > /run/secrets/accipiter/accipiter_jobs_key
```

Accipiter does not start if the directory or a file in it is readable by other system users
(OPS-4.1). On Linux and macOS, no entry may have a permission bit for the group or for others:

```sh
chmod 0700 /run/secrets/accipiter
chmod 0600 /run/secrets/accipiter/*
```

On Windows, the access control list of the directory and of each entry may grant read access only
to the owner, `SYSTEM` and `Administrators` (OPS-4.1).

### Check it

`accipiter check` validates the configuration without serving anything or changing anything
(ADM-2.4). It prints `ok` and exits 0, or one line per problem, then `ACC_ADM_CONFIG_INVALID`,
and exits 1 (ADM-2.11). Every command that reads the configuration takes it with `--config`,
which may be repeated (ADM-2.10).

```sh
/opt/accipiter/accipiter check --config /etc/accipiter/accipiter.toml
```

Each problem says the file, the line where the key is written, the key, what is wrong with it and,
when the key or its value has to be one of a list, that list (ADM-2.11a). A key that is absent has no
line. Your values are never printed:

```text
/etc/accipiter/accipiter.toml:11: identity.issuers[0].lane: value not allowed, expected one of: agents, external, screen (ADM-2.3)
/etc/accipiter/accipiter.toml: receipts.signing_key: required (ADM-2.9)
ACC_ADM_CONFIG_INVALID
```

With `--connect`, it also reads each target the configuration names (issuers, audit log, seals,
work storage, secrets, active model and publication) and prints `ok <target>` or
`FAIL <target> <code>` for each (ADM-2.4a). On a first installation `active_model` and
`publication` fail until a model is activated and Mergus publishes; that does not stop the
replica from serving administration (API-9.2a).

```sh
/opt/accipiter/accipiter check --connect --config /etc/accipiter/accipiter.toml
```

## 3. Start the server

Run the server as the user that owns the secrets directory:

```sh
/opt/accipiter/accipiter serve --config /etc/accipiter/accipiter.toml
```

At start-up Accipiter checks, in order, the configuration, the engine version, the contract
versions of the Mergus manifest it supports, and the availability of the audit log and the keys
(ADM-2.8). Everything `serve` writes is one JSON object per line, with `timestamp`, `level` and
`message` (ADM-10.4). A start-up failure is one line of level `error` for each line of the report
of `check`, or one whose `message` is `<code>: <message>`; either way it exits 1. Start-up failures
are the secrets (`ACC_OPS_SECRETS_PERMISSIONS`, `ACC_OPS_SECRET_INVALID`, OPS-4.1, OPS-4.1a), a
seals place shared with another place (`ACC_OPS_SEALS_NOT_SEPARATE`, OPS-2.1), a durable store
without conditional writes (`ACC_OPS_CONDITIONAL_WRITE_UNSUPPORTED`, OPS-2.3) and two uses that
share a key (`ACC_OPS_KEY_REUSED`, OPS-4.3a). With `doors.api.tls.mode = "direct"`, a certificate
file that cannot be read or holds no PEM certificate, or a private key that does not match the
certificate, prints `ACC_INTERNAL: cannot use the TLS certificate of doors.api.tls`, naming no
path and no content; a private key secret that is not one PEM private key is
`ACC_OPS_SECRET_INVALID` (API-2.2, OPS-4.1a). Once it listens, standard output carries the line
`started`, and later `stopping` and `stopped`; standard error carries the restricted technical log
(ADM-10.4, OPS-5.3).

It stops on SIGTERM or SIGINT (Ctrl-C on Windows): it gives the requests in progress up to 20
seconds, closes its audit chain, issues a seal and exits 0, all within 30 seconds (ADM-10.3). Do not
kill it before that.

### The container image

The image `ghcr.io/eribertocz/accipiter:<version>` holds the programs of the Linux archive, byte for
byte, and what they need to run, certificate authorities included (CIN-4.7). Verify it and take its
digest as [`verify-a-release.md`](verify-a-release.md#the-container-image) explains. By default it
runs `accipiter serve --config /etc/accipiter/accipiter.toml` as the unprivileged user
`65532:65532`, and it works with a read-only root file system:

```sh
docker run --detach --name accipiter --read-only --cap-drop=ALL \
  --publish 8443:8443 \
  --volume /etc/accipiter/accipiter.toml:/etc/accipiter/accipiter.toml:ro \
  --volume /run/secrets/accipiter:/run/secrets/accipiter:ro \
  --volume accipiter-tmp:/var/lib/accipiter/tmp \
  "ghcr.io/eribertocz/accipiter@${digest}"
```

- The configuration is that of section 2, with `doors.api.listen = "0.0.0.0:8443"`: the interface it
  names is one inside the container.
- For [the MCP door](#the-mcp-door-for-assistants), write `doors.mcp.listen = "0.0.0.0:8444"` and add
  `--publish 8444:8444`.
- The secrets directory and its files belong to the user `65532`, with the permissions of section 2
  (OPS-4.1).
- `/var/lib/accipiter/tmp` is the place of `storage.local_temp.path`. It must allow the execution of
  its files, since a worker process loads the signed extensions of DuckDB from there (EXD-3.5a): do
  not use `--tmpfs` without the option `exec`.
- The image also declares the volumes `/var/lib/accipiter/durable`, `/var/lib/accipiter/seals` and
  `/var/lib/accipiter/work`, for places that are local directories (OPS-2.8). Give a named volume to
  each one you use: a volume without a name can be deleted with its container.
- `docker stop --timeout 35 accipiter` stops it as this section states; the 10 seconds that Docker
  waits by default may be too short.
- Its health check runs `accipiter probe` (section 4): `docker ps` shows `healthy` when the replica
  is ready.

`accipiter-<version>-linux-x86-64.oci.tar`, a file of the release, is the same image for machines
without access to `ghcr.io`. Copy it to a registry of your own, which keeps its digest:

```sh
skopeo copy --preserve-digests oci-archive:accipiter-0.10.0-linux-x86-64.oci.tar \
  docker://registry.company.example/accipiter:0.10.0
```

`docker load` reads this file only when Docker uses the containerd image store; with the classic
store it fails.

## 4. Check it is healthy and ready

Ask both health checks through the address the clients use. Each answers only with a status code
(API-9.3).

```sh
curl -s -o /dev/null -w '%{http_code}\n' https://accipiter.company.example/healthz
curl -s -o /dev/null -w '%{http_code}\n' https://accipiter.company.example/readyz
```

- `GET /healthz` answers 200 if the main process is alive. It checks no dependency (API-9.1).
- `GET /readyz` answers 200 only if the replica can serve requests: audit log, signing keys and
  durable storage available, and at least one worker process ready; otherwise 503. The
  dependencies are checked in the background every 5 seconds (API-9.2). A replica with no active
  model or no adopted publication is still ready, so that a first model can be registered and
  activated; data requests then receive `ACC_REC_NO_ACTIVE_MODEL` or
  `ACC_REC_NO_DATA_PUBLICATION` (API-9.2a).

Send traffic to a replica only while its `/readyz` answers 200.

On the machine of the replica, `accipiter probe` asks `/readyz` of the door that the configuration
declares. It prints nothing and exits 0 when the answer is 200, and 1 in every other case
(ADM-10.2):

```sh
/opt/accipiter/accipiter probe --config /etc/accipiter/accipiter.toml
```

## 5. Upgrade from the previous minor version

A new version reads by itself all that the previous one left in the durable place and in the seals
place: the audit log, the kept receipts, the receipt keys, the models with the active one, the
adopted publications and the marks (ADM-8.3). There is nothing to convert.

**Before 1.0.0 two versions never run at once.** Every replica of the previous version stops before
the first one of the new version starts, so an upgrade has a pause. The previous version is not
promised to read what the new one writes: to go back, you restore the copy that you took before the
upgrade.

Go one minor version at a time, each with the guide of the version you go to.

### From 0.10.0 to 0.11.0

Follow the steps of [the previous upgrade](#from-090-to-0100) with the archive of 0.11.0, without its
step 5: 0.11.0 reads again the table `[jobs]` and the four keys of `[doors.api]` that 0.10.0 refused.
An installation that does not add `[jobs]` starts the same processes as before.

**The statuses of the requests** are in the work place from 0.11.0, and leave by themselves
`request_status_ttl_seconds` after the request ends, 900 by default (API-6.4). Those that earlier
versions wrote stay in the durable place, under `requests/`, and 0.11.0 neither reads nor deletes
them. Once no replica of 0.10.0 runs, and if you will not go back, whoever administers the store may
delete that folder. Never delete another one of the durable place.

**What changes for your clients:**

- The jobs, `/v1/jobs`, answer as [this guide says](#jobs-queries-in-the-background). Without
  `[jobs]`, creating one answers `ACC_JOB_NOT_ENABLED`.
- The exports, `/v1/exports`, the pages, `/v1/pages`, and the batches, `/v1/batch`, answer as
  [this guide says](#exports-pages-and-batches), also with `[jobs]` only.
- A request sent again with its idempotency key shares the first while it runs, or gets the job it
  became. Once a query ended, it runs again as a new request, with another receipt, which the cache
  normally answers (REC-10.3a). The same key with another request answers
  `ACC_REC_IDEMPOTENCY_CONFLICT` (REC-10.4).
- Browsers of an allowed origin may send `Idempotency-Key` and `Prefer` (API-2.6).

**To go back to 0.10.0**, do as the previous upgrade says for 0.9.0, and delete from the configuration
what its step 5 names: 0.10.0 does not start with it. The jobs are lost: collect their results first.

### From 0.9.0 to 0.10.0

1. Download and verify the archive of 0.10.0 (section 1), and unpack it into another directory. Read
   below what it says of [data written by 0.6.0 or earlier](#data-written-by-060-or-earlier).
2. Take every replica out of the load balancer and stop it (section 3). Wait until each one has
   written `stopped`.
3. Take a copy of the durable place and of the seals place, with the means of your store, and of the
   configuration files. Keep it, and the secrets directory, until you are sure that you will not go
   back.
4. Replace both programs, `accipiter` and `accipiter-worker`, on every machine, or the image.
5. Delete from the configuration, if it has them:
   - the tables `[jobs]` and `[executors.clickhouse]`, with everything under them;
   - the keys `buffer_before_first_byte`, `batch_max_requests`, `batch_result_ttl_seconds` and
     `request_status_ttl_seconds` of `[doors.api]`.

   They are of later versions: 0.9.0 accepted them and did nothing with them, and 0.10.0 does not
   start with them, `not yet available` (ADM-2.12). Then check the configuration with `accipiter check`
   of 0.10.0 (section 2), which says the file, the line and what to write for each thing to correct.
6. Start every replica. Put each one back once its `/readyz` answers 200 (section 4).

No other key of the configuration was removed. The MCP door stays off until you
[turn it on](#the-mcp-door-for-assistants).

A session that a client had open, a result of the cache and the status of a request may stop being
valid: the client opens another session, and the result is calculated again.

**What changes for your clients and your scripts:**

- The lines of `accipiter check` name the line of the file, `<file>:<line>: <key>: <message> (<rule>)`,
  and two messages go on with `, expected one of:` and a list (ADM-2.11a). A script that reads them has
  to admit both.
- The catalog has the version `1.1.0` of its contract, `accipiter.catalog`. Its `catalog_version`
  changes once with the upgrade, also when the model does not: a client that keeps the catalog
  receives it again.
- A request whose body breaks off, because the client ends its side before the length it announced or
  breaks the form of the transfer, has no answer: the connection closes (API-2.12).
- A body over the limit answers 413, `ACC_REC_REQUEST_TOO_LARGE`, on every path, also where the
  function takes no body (API-2.8).
- The error `E0H-01`, of an element that the model marks unusable, has always the same message: `The
  model marks a requested element unusable; Menura states the cause in its load warnings when it loads
  the model` (REC-6.4a). A client that read a name in it finds the element in the location of the
  error.

**To go back to 0.9.0**, stop every replica of 0.10.0, restore the copy of step 3 over the durable
place and the seals place, put back the configuration and the programs of 0.9.0, and start them. What
0.10.0 wrote since the upgrade is not in that copy: keep it apart first if you need its audit log.

### Data written by 0.6.0 or earlier

0.10.0 reads one form of each thing it keeps. Two forms of old versions are not among them. Look for
them in the copy of step 3, before you go on to step 4. Here the copy is the directory `copy`, with the
files of the durable place in `copy/durable` and those of the seals place in `copy/seals`.

**Audit records of 0.4.0 or earlier.** Those versions wrote each record in an object of its own; since
0.5.0, an object is a list of records, which begins with `[`. This prints the objects of the old form,
`audit/<chain_id>/<number>.json`:

```sh
grep -rL '^\[' copy/durable/audit
```

If it prints nothing, there is nothing to do. If they stay in the durable place, in 0.10.0:

- every verification, of the API or with `accipiter audit verify`, answers `ACC_AUD_INTEGRITY_BROKEN`,
  whatever its range (AUD-8.3);
- forwarding sends nothing of those chains and goes on with the others, with the alarm
  `audit_forward_failed` open for as long as they are there (AUD-8.8);
- no expired day of the audit log ends, also one that has no records of those chains: the records of
  the other chains are deleted, but the period key of the day stays, and `audit_integrity_broken` is
  raised, and `audit_expiry_failed` once a day has waited 24 hours (AUD-9.9a).

So move them apart before step 4, with every replica stopped:

1. Take from the durable place the whole folder `audit/<chain_id>/` of each chain that the command
   names, and keep it in another place, with the same names. The copy of step 3 has it too, with the
   seals and the period keys (`audit-keys/`) that go with it: keep that copy for as long as you need
   those records.
2. To verify and read them, use 0.9.0 over that copy: `accipiter backup verify --config <file>
   --source copy` of 0.9.0 reads both forms.
3. In 0.10.0, a seal that names one of those chains no longer matches: a verification whose range
   reaches that seal answers `seal_mismatch`. Verify those days with 0.9.0 over the copy.
4. From then on Accipiter does not know those records. To keep them for as long as your retention
   says, and to delete them afterwards, is up to you.

**Receipts and statuses of requests of 0.6.0 or earlier.** They hold their owner without the owner
digest key. 0.10.0 serves them to nobody (OPS-2.14b), and `accipiter backup verify` answers
`ACC_AUD_UNAVAILABLE` for a copy that has one of them (ADM-10.9). The owner that 0.10.0 reads begins
with `k1:`. This prints the objects without it, kept receipts, `receipts/<request_id>`, and statuses,
`requests/<request_id>/status/<number>`:

```sh
grep -rL --exclude=cancel 'k1:' copy/durable/receipts copy/durable/requests
```

They do no harm to a replica. If you need the receipts, read them with 0.9.0 over the copy. To have
`accipiter backup verify` of 0.10.0 pass over your copies, move them apart in the same way, with every
replica stopped.

Accipiter neither deletes nor changes any of these objects because of their form, except that a kept
receipt leaves with the day of its audit records.

### From 0.8.0 to 0.9.0

Follow the section 5 of the
[guide of 0.9.0](https://github.com/eribertocz/accipiter/blob/v0.9.0/docs/installation.md), and only
then the steps above.

## 6. Uninstall

Stop every replica (section 3) and delete the programs or the image, the configuration files and
the service definition you created. Accipiter deletes nothing in the places you own; what stays
there is yours to keep or remove (OPS-2):

- **Durable place** (`storage.durable.url`): the audit log, the receipts, the registered models,
  the active model and its history, the list of adopted publications, the public history of the
  receipt and ticket signing keys (OPS-2), the marks of the purges of the cache under
  `cache-marks/` (CCH-7.4), and one probe object `_accipiter/probes/<UUIDv7>` per
  start-up (OPS-2.3). Accipiter's store offers no deletion there (OPS-2.2). The audit log is the
  record of who saw what: keep it for its retention (`audit.retention_days`) before you delete it.
- **Seals place** (`storage.seals.url`): the seals of the audit log and their time stamps
  (`.tsr`). The place must be append only and locked against change and deletion (OPS-2), so
  removing them is a decision of the store's owner. They are needed to verify the audit log. On
  a local seals place, lift the protection of the files first (OPS-2.11): `chattr -i` on Linux,
  `chflags nouchg` on macOS, or remove the denying entry of their access control list on Windows.
- **Copy of the seals** (`storage.seals_copy.url`, when declared): the same objects as the seals
  place (OPS-2.12), kept as long as the seals.
- **Work place** (`storage.work.url`): disposable objects (the list of closed session tickets,
  the counts of the daily quotas under `limits/quota/`, which name no user (LIM-4.4a), and the
  shared cache, jobs, results and exports that OPS-2 places there), each with an expiry
  that the store's own expiry rule also applies (OPS-2.5).
- **Secrets directory** (`secrets.directory`): the private keys and credentials you wrote there
  (OPS-2, OPS-4.1). Accipiter only reads them.
- **Local temporary disk** (`storage.local_temp.path`): its content is deleted at the end of each
  request and at start-up (OPS-2); the directory itself stays.

## For clients

- Every path of the API is under the base address `https://<host>:<port>/v1/`, except
  `/.well-known/…`, `/healthz` and `/readyz` (API-1.2).
- Within `/v1`, a change never breaks an existing client: only paths, optional input fields and
  output fields are added. An incompatible change requires `/v2` (API-1.2).
- Before 1.0.0, the contracts may change between minor versions, and each change is listed in the
  release notes (CON-1.5). A client therefore declares the minor versions of Accipiter it was
  tested with, and reads the release notes before it accepts a new one.
