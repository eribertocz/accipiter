# DuckDB executor

## Purpose

How Accipiter runs a compiled plan on DuckDB: which engine and extensions, how the engine is
prepared and locked, how sources are attached read-only and pinned to a version, how the query
runs, and how limits, cancellation and errors are handled. The worker processes themselves are
in `duckdb-workers.md`.

## Depends on

[`duckdb-workers.md`](duckdb-workers.md) (EXD-1), [`../behavior/request-path.md`](../behavior/request-path.md) (REC-1.3, REC-7.2, REC-8.5), [`../behavior/limits/basic.md`](../behavior/limits/basic.md), [`../behavior/errors.md`](../behavior/errors.md) (ERR-1.6), [`../behavior/session/publications.md`](../behavior/session/publications.md).

**[Verified: official documentation, 2026-11-28]**

| Fact | Source |
|---|---|
| DuckLake is attached read-only with `READ_ONLY` and pinned to a version with `SNAPSHOT_VERSION`; every table is then read at that version | DuckLake documentation, "Connecting" and "Time Travel" |
| DuckDB limits memory (`memory_limit`), threads (`threads`) and temporary disk (`max_temp_directory_size`); restricts files with `enable_external_access` and `allowed_directories`; and blocks changes with `lock_configuration` | DuckDB documentation, "Configuration" and "Securing DuckDB" |
| The official Rust client (`duckdb`, of the DuckDB project) delivers results in Arrow by batches, allows interrupting a query from another thread and bundles the compiled engine (`bundled`) | DuckDB documentation, Rust client |

**Design consequence.** `memory_limit` is per DuckDB instance, not per query. Each worker process
therefore has its own instance and serves **one query at a time**: the memory cap is then, in
practice, per query.

## EXD-2 Engine and extensions

- **EXD-2.1.** Accipiter bundles, compiled into its binary, the exact DuckDB version pinned by the Menura version it was built with. It does not use a DuckDB installed on the system.
- **EXD-2.2.** At start-up, each worker process MUST check that the engine version is the expected one. If it is not, Accipiter MUST NOT start (`ACC_EXD_ENGINE_VERSION`).
- **EXD-2.3.** The engine MUST NOT download or install extensions while running. Automatic installation and loading of extensions MUST be disabled.
- **EXD-2.4.** The extensions present are a closed list, fixed when Accipiter is built: `icu` (required by Menura) and the storage extensions needed to read the sources. In 0.3.0, which reads local DuckDB files only (EXD-4.9), the list is `icu` and `parquet`. **From 0.4.0** the list is `icu`, `parquet`, `ducklake` and `sqlite`, and 0.4.0 reads DuckLake catalogs whose metadata catalog is a local DuckDB file or a local SQLite file and whose data is on local disk; that is, a `catalogs[]` entry whose `location` is `ducklake:<file>` (Mergus profile `local`) or `ducklake:sqlite:<file>` (Mergus profile `shared`), and whose `data_path` is absent or a local directory, where a local path is one without `://` (EXD-4.5, MG-REQ-0521). A request that needs a table of a catalog in another form (`ducklake:postgres:`, or a `<file>` or `data_path` with `://`) fails with `ACC_EXD_PIN_KIND_UNSUPPORTED`, and the publication is adopted all the same; the object storage extension (`httpfs`) is not present, and it enters only with the version that first reads remote sources, after a decision of its own (decisions 0095 and 0096). A worker holding a `ducklake:<file>` catalog attached keeps Mergus from committing to it, because the Mergus profile `local` serves one process only (MG-REQ-0521, MG-REQ-0524): a deployment where Mergus publishes while Accipiter reads uses the profile `shared`.
- **EXD-2.4a.** **Pinned extension binaries.** `ducklake` and `sqlite` are the extension binaries that the DuckDB project publishes and signs for the pinned DuckDB version and for each platform of TEC-1.5 (the project publishes `sqlite` under the file name `sqlite_scanner`); neither is compiled by Accipiter (decisions 0096 and 0103). The repository pins, for each of these extensions and each platform, the address of the file and the SHA-256 of the extension as loaded. A build step that runs before compilation, never the compiler or a build script, fetches them and fails if a hash differs; a pin is taken with the repository task `pin-extension`, which fetches the named extension file for one platform from the DuckDB project's extension address for the pinned DuckDB version (`https://extensions.duckdb.org/v<version>/<platform>/<file>.duckdb_extension.gz`) and prints the SHA-256 of the decompressed file, writing nothing; the binary embeds them, so each platform still has one binary and nothing is downloaded at run time.
- **EXD-2.4b.** **Loading.** While the connection is prepared (EXD-3.2, step 1), the worker writes each to its private extension directory (EXD-3.5a), checks its SHA-256 again (a difference is `ACC_EXD_ENGINE_VERSION` and the worker does not start), and loads it from that file with the engine's signature check on: unsigned extensions are never allowed. Those extensions are loaded only while the connection is prepared, come inside the binary, and MUST NOT set session settings or replace functions the result of the SQL depends on. **[Verified: Menura specification author, EXE-1.2 as corrected for Menura 1.2.0, 2026-11-28]** The signed `ducklake` and `sqlite` of the pinned DuckDB version load this way on the four platforms of TEC-1.5 **[Verified: the tests `exd_2_4_…` in the `platforms` jobs of CI, Windows x86-64 at commit `08807d9`, 2026-12-20]**.
- **EXD-2.5.** The time-zone data of the engine is that of the pinned DuckDB build, through its `icu` extension (Menura EXE-6.1), and EXD-2.2 checks that build. The plan's `producer.tzdata_version` (Menura E6-5.5) names the compiler's time-zone data and is never compared with the engine's (Menura EXE-6.2): a difference between them is not `REXE-03`, and the DuckDB executor raises `REXE-03` for no time-zone reason.

## EXD-3 Preparing the engine

- **EXD-3.1.** Each worker process sets, at start-up: memory cap, number of threads, its own temporary directory and the maximum size of that directory. The values come from the configuration of its lane (`behavior/limits/`).
- **EXD-3.2.** File access is restricted to what is needed, in this order, which DuckDB does not allow to change afterwards: (1) load the extensions of EXD-2.4; (2) set `allowed_directories` to the locations of the sources of the manifest (which may be remote prefixes such as `s3://bucket/prefix/`) and its own temporary directory; (3) set `enable_external_access = false`; (4) attach the catalogs; (5) lock the configuration (EXD-3.3). **[Verified: DuckDB documentation, "Securing DuckDB"; remote prefixes in `allowed_directories` work since DuckDB 2.0, 2026-11-28]**
- **EXD-3.2a.** `allowed_directories` also allows **writing** to those locations. Protection against writing does not come from it: it comes from attaching read-only (EXD-4.2) and from credentials that only allow reading. The three barriers are mandatory.
- **EXD-3.3.** Once preparation ends, the configuration is locked (`lock_configuration`). No query can change it.
- **EXD-3.4.** The SQL of Menura for DuckDB depends on no session setting (Menura E6-4.10; its integration tests it with another time zone and another integer division). The executor sets no setting that affects results, and MUST NOT depend on any. **[Verified: Menura specification author, 2026-11-28]**
- **EXD-3.5.** The temporary directory is emptied when the process starts and when it ends. At start-up, Accipiter checks that the directory exists, belongs only to it and is not readable by other users. Encryption is not something Accipiter can see: the deployment places the directory on an encrypted local volume (the disk encryption of the system on any platform) or in memory (`tmpfs` on Linux), and the installation guide says so (CIN-4.6). No encryption of the temporary files of an in-memory database was found in the DuckDB documentation; encryption is therefore asked of the volume.
- **EXD-3.5a.** **Extension directory.** Each process that runs the engine has, besides its temporary directory, a private directory of its own for the extension files of EXD-2.4: `<storage.local_temp>/extensions/<process id>/`, checked at start-up like the temporary directory (EXD-3.5). It holds only those files, because a loaded extension cannot be removed while the process lives on every platform (on Windows the file stays locked until the process exits, and DuckDB never unloads an extension). The process that started a worker removes the worker's extension directory once the worker has exited. At start-up, Accipiter removes the extension directories of processes that no longer run and leaves those of live processes, so replicas that share `storage.local_temp` never touch each other's file. In single-process mode (EXD-1.6) the directory of the program's own process is removed at its next start. The temporary directory of EXD-3.5 never holds the extension files (decision 0098).
- **EXD-3.6.** The working database of each process is in memory. Accipiter creates no tables, functions or views in it, nor in any attached source. The only objects it creates are the names of EXD-4.1b, in databases in memory of their own, which hold no data. Making an attached database the default of the connection (EXD-4.1) creates nothing.

## EXD-4 Sources and versions

- **EXD-4.1.** **The tables of a request.** The SQL of Menura never attaches anything. It names each relation by its `source`, which is the `name` of a table of the manifest, never its `physical` (MG-REQ-0219.1, decision 0126). The tables a request **needs** are those whose `name` equals a `source` of the plan's `lineage[].physical_inputs` (Menura PLN-4.5) or of its `cache_key.data_versions`, when that is not `null`: it lists every relation the SQL scans, one read without any of its columns (`COUNT(*)`) included (PLN-3.3a). A needed `source` with no table fails with `ACC_EXD_SOURCE_UNAVAILABLE`. The parts of a `source` are those of an SQL qualified name (Menura E6-4.3): a part may be written between double quotes, a dot inside them separates nothing, `""` inside them is one `"`, and the quotes that delimit a part are not part of the name. A needed `source` that is not such a name, or that has other than two or three parts, fails with `ACC_EXD_SOURCE_UNAVAILABLE`. A `source` of three parts `c.s.t` is read under the database name `c`; one of two parts `s.t`, under the default database of the connection (Menura EXE-1.4), named by the plan's `data_source`, which the executor makes the default (`USE`). All the needed tables under one database name MUST share one `location` and one kind of `pin`; otherwise the request fails with `ACC_EXD_PIN_KIND_UNSUPPORTED`.
- **EXD-4.1a.** **`live` tables.** The `location` of a `live` `duckdb` table is attached read-only under the database name of EXD-4.1, and the SQL reads it with no step in between. Its `physical` MUST equal its `name`; otherwise it cannot be read, and a request that needs it fails with `ACC_EXD_PIN_KIND_UNSUPPORTED`. When `cache_key.data_versions` is `null`, a relation scanned without any of its columns is in no list of the plan (decision 0081), so the request also attaches the publication's other `live` `duckdb` tables: under a name with needed tables, only the `location` of those tables; under a name with none, its `location` only when all its tables share one, and nothing otherwise.
- **EXD-4.1b.** **DuckLake tables.** Mergus stores a table under its `physical`, one identifier that may hold dots, such as `gold.sales.orders__a3f9c2d1`, in the default schema of the catalog (MG-REQ-1201.2). The executor attaches the catalog as EXD-4.5 states under a name of its own that no `source` can have, and gives the SQL the names it uses: a database in memory with the database name of EXD-4.1, in it the schema of the `source`, and in that schema one view with the last part of the `source`, `SELECT *` over the physical table and nothing else. `physical` and the parts of the `source` are written as quoted identifiers with every `"` doubled. The names given are those of the needed tables; when `cache_key.data_versions` is `null`, also those of every other DuckLake table of the same catalog. A name is created once and kept while its catalog stays attached. A needed table whose `physical` the catalog does not hold fails with `ACC_EXD_SOURCE_UNAVAILABLE`; one that is not needed is left out. The view changes no value, type nor row, and the SQL and its parameters travel as Menura gave them (REC-1.3).
- **EXD-4.2.** Every source is attached **read-only**, with credentials of Accipiter that only allow reading.
- **EXD-4.3.** Credentials are handed to the engine as in-memory secrets. They MUST NOT be stored on disk by the engine or appear in logs or error messages.
- **EXD-4.4.** **Pinned read.** A DuckLake catalog is attached pinned to the catalog version of the publication (`SNAPSHOT_VERSION`). Accipiter adds no version clauses to the SQL (REC-1.3): pinning happens when attaching.
- **EXD-4.5.** The catalog version comes from the manifest: `catalogs[]` carries one entry `{engine, location, snapshot_id, data_path}` per DuckLake catalog, and a publication commits all its gold layer in a single `snapshot_id`. `location` is the attach string of the metadata catalog, without credentials (`ducklake:<file>`, `ducklake:sqlite:<file>` or `ducklake:postgres:<keyword string>`), and the `location` of each table of that catalog equals it; `data_path`, which may be absent, is the directory or prefix of its data files (MG-REQ-0254.8, manifest contract 1.3.0). The executor attaches each catalog once, under the name of EXD-4.1b, as `ATTACH '<location>' AS <name> (READ_ONLY, SNAPSHOT_VERSION <snapshot_id>, DATA_PATH '<data_path>')`, leaving out `DATA_PATH` when `data_path` is absent, so that the data path recorded in the catalog's own metadata applies. The worker builds this statement only from the manifest, never from the plan's SQL (REC-1.3): `location` and `data_path` are written as SQL string literals with every `'` doubled, and `snapshot_id` as a decimal integer. A needed table whose `location` differs from its catalog's fails with `ACC_EXD_PIN_KIND_UNSUPPORTED`. **[Verified: Mergus decision 0055, MG-REQ-0258, 2026-11-28; Mergus decision 0100, MG-REQ-0254.8, 2026-12-12]**
- **EXD-4.6.** **Version guarantee (`REXE-04`).** In DuckLake, the `data_token` of a table is the catalog version in which it last changed, and is never greater than the `snapshot_id` of its catalog (MG-REQ-0258). Before executing, the executor checks, with the pinned manifest and without querying the data store: that each version of `cache_key.data_versions` matches the manifest table whose `name` equals its `source`: an entry of `period` `*` is the `data_token` of that table; an entry of a named period, of a partitioned table or of a summary (Menura PLN-3.3), is the catalog version in which that period last changed, which differs between periods (MG-REQ-0213, MG-REQ-0218.3, MG-REQ-0237.8), and MUST be a decimal integer not greater than the `snapshot_id` of its catalog; that the `pin.snapshot_id` of each table equals the `snapshot_id` of its catalog; and that the catalog is attached at that `snapshot_id`. If anything does not match, the request fails with `REXE-04`, is not executed and nothing is stored.
- **EXD-4.7.** If the requested version no longer exists (the `readable_until` of the manifest has passed, MG-REQ-0255), the request fails with `ACC_EXD_VERSION_EXPIRED`. The executor reports it in two cases only: before attaching, when the `readable_until` of the pinned manifest has passed by the injected clock; and when the store answers, while attaching or reading, that the pinned catalog version or one of its files does not exist. A store that does not answer, or rejects the credentials, gives `ACC_EXD_SOURCE_UNAVAILABLE` (EXD-6.7), never this code. The core answers this code as `ACC_SES_PINNED_STATE_GONE` for a request with a ticket (SES-7.4), and retries a request without a ticket once under SES-7.5.
- **EXD-4.8.** A worker process is prepared for one publication at a time. To read another, it detaches and attaches again. Which processes serve which publication is decided in `behavior/limits/`.
- **EXD-4.9.** **Live tables.** A source without versions (a DuckDB file, Parquet) is attached read-only, without pinning. Its results are never stored in the cache (REC-7.2). **In 0.3.0** the only source read is a `live` table whose `engine` is `duckdb`: its `location` is a DuckDB database file, attached read-only under the name of EXD-4.1. A Parquet `live` source cannot be attached without a view, which EXD-3.6 forbids, so it waits for the `parquet_files` pin. A table with any other pin (`ducklake_snapshot` included, which arrives in 0.4.0) or a `live` table of another engine fails, when a request needs it, with `ACC_EXD_PIN_KIND_UNSUPPORTED`; the publication is adopted all the same.
- **EXD-4.10.** Before reading a source, the executor checks that its actual type is the one declared in the manifest. If it is not, the request fails with `ACC_EXD_SOURCE_ENGINE_MISMATCH`.
- **EXD-4.11.** **Engine, location and pin.** The engine and the logical location of each table come from the manifest (MG-REQ-0254), and the way to read it, from its `pin {kind, …}` (MG-REQ-0253.2). The configuration of Accipiter only supplies the read-only credentials, per data source, under `executors.duckdb.sources.<name>`, where `<name>` is the first part of a three-part `source`, or the plan's `data_source` for the default database (EXD-4.1); no Mergus document carries credentials. A local DuckDB file needs no credentials, and its data source may then have no entry.
- **EXD-4.12.** **Pins supported in the MVP:** `ducklake_snapshot` and `live` **[Default]**. A request that needs a table with another pin (`iceberg_snapshot`, `delta_version`, `parquet_files`, `connect`) fails with `ACC_EXD_PIN_KIND_UNSUPPORTED`; the publication is adopted all the same and the other tables are served.
- **EXD-4.13.** If the manifest marks a table as encrypted (`encrypted = true`), the key is read from the secrets store of Accipiter. If it is missing, the table cannot be read (`ACC_EXD_SOURCE_UNAVAILABLE`).

## EXD-5 Execution

- **EXD-5.1.** The SQL is sent as it is in the plan, as a prepared statement. Parameters are bound by position. Accipiter MUST NOT insert values into the SQL text.
- **EXD-5.2.** Each parameter is converted to the engine type according to the normative table of the executor contract. A decimal MUST NOT pass through a floating-point number.
- **EXD-5.3.** If a parameter cannot be converted according to that table, the request fails with `ACC_EXD_PARAMETER_TYPE` without executing.
- **EXD-5.4.** The result is delivered in Arrow batches as the engine produces them. The executor does not accumulate the complete result in memory.
- **EXD-5.5.** Each type of the result is delivered with the Arrow type fixed by the normative table of the executor contract. The delivered schema is checked against the plan (REC-8.5). The values are those the engine reads from the data store: DuckDB writes a `HUGEINT` column in Parquet as `DOUBLE`, so a DuckLake table already holds its long values rounded, and Accipiter can neither see nor repair it (#525).
- **EXD-5.6.** NaN values leave as standard NaN.
- **EXD-5.7.** A worker process executes only read statements. A statement of the plan that is not a single read query MUST be rejected with `ACC_EXD_NOT_A_QUERY`. (It is a second barrier: Menura already guarantees a single statement.)

## EXD-6 Limits, cancellation and errors

- **EXD-6.1.** **Rows.** The main process counts rows as they arrive. On exceeding the effective maximum, it interrupts the query and the request fails with `REXE-01`.
- **EXD-6.2.** **Time.** The main process measures time from the start of the execution. On exceeding the effective maximum, it interrupts the query and the request fails with `REXE-02`.
- **EXD-6.3.** **Cancellation.** Cancelling interrupts the query inside the engine. If the worker process does not confirm the interruption within 5 seconds **[Default]**, the main process terminates it and starts another.
- **EXD-6.4.** **Memory.** If the query exceeds the memory cap and the temporary disk, the request fails with `ACC_EXD_RESOURCES_EXCEEDED`. The worker process keeps serving if the engine remained healthy; otherwise it is replaced.
- **EXD-6.5.** **Engine errors.** If the error message of the engine starts with the prefix `<CODE>:` defined by the executor contract, the request fails with that Menura code. Any other engine error becomes `ACC_EXD_ENGINE_ERROR`, one that a stored value causes included, such as a value outside the range of its declared type.
- **EXD-6.6.** The original message of the engine is written nowhere (ERR-1.6). The detail the executor gives for the restricted log is `duckdb: ` followed by the type of the engine error: the text of the message before its first `: `, when that text ends with ` Error`, holds only ASCII letters and spaces and has at most 40 characters (for example `Conversion Error`); otherwise `unknown`.
- **EXD-6.7.** **Unreachable data store.** If the source does not answer or the credentials fail, the request fails with `ACC_EXD_SOURCE_UNAVAILABLE`.

## EXD-7 Progress and estimate

- **EXD-7.1.** While a query runs, the executor reports at least: elapsed time and rows delivered. The worker process also reads the progress percentage of DuckDB through the safe interface of the pinned crate (`set_query_progress_tracking` and `ProgressHandle`), and reports it, marked as approximate, every second **[Default]**. A percentage that the engine does not know is reported as absent, and it never goes back in one execution. **[Verified: `duckdb` 1.20001.0, `progress.rs`, 2027-01-01]**
- **EXD-7.2.** For "check and estimate", the executor asks the engine for its plan without executing (`EXPLAIN`), which carries the estimated cardinality of each operator, computed from table statistics and heuristic rules. From it the executor derives the cost class and the approximate rows of the result. The plan of the engine is never delivered to the client. **[Verified: DuckDB documentation, "Profiling", 2026-11-28]** Its reliability over DuckLake is measured in 0.11.0; if it is poor, the class is `unknown`.

## EXD-8 Fidelity

- **EXD-8.1.** The Menura conformance cases that have an expected result MUST run through this complete executor (processes, channel, conversion of parameters and of types). Every result MUST match the expected one. They are the cases under `conformance/cases/` of the Menura repository at the commit Accipiter pins (the commit of `menura-core` in TEC-3) whose `expect.outcome` is `plan` or `runtime_error` and that carry `expect.rows`, with the models and data of `conformance/models/` (Menura CS-1, CS-2). They are fetched at that commit, never copied into Accipiter (TST-3.5).
- **EXD-8.2.** That test is repeated on every change of version of Menura, of DuckDB or of the Rust client.

## Fields, configuration and codes

```toml
[executors.duckdb]
mode = "workers"                      # workers | in_process (EXD-1.6)
allow_in_process_in_production = false
cancel_grace_seconds = 5
worker_max_queries = 10000
worker_max_lifetime_seconds = 86400

[executors.duckdb.sources.gold]       # first part of a three-part source, or data_source for the default database (EXD-4.1)
credentials = "secret:gold_readonly"  # engine and location come from the manifest (EXD-4.11)
max_concurrent_queries = 6            # optional (LIM-9.1)
```

Memory, threads and temporary disk per process are declared per lane (`behavior/limits/`).

| Code | Rule | Class |
|---|---|---|
| `ACC_EXD_ENGINE_VERSION` | EXD-2.2 | Does not start |
| `ACC_EXD_VERSION_EXPIRED` | EXD-4.7 | `gone` |
| `ACC_EXD_SOURCE_ENGINE_MISMATCH` | EXD-4.10 | `unavailable` |
| `ACC_EXD_PIN_KIND_UNSUPPORTED` | EXD-4.12 | `unavailable` |
| `ACC_EXD_SOURCE_UNAVAILABLE` | EXD-6.7 | `unavailable` |
| `ACC_EXD_PARAMETER_TYPE` | EXD-5.3 | `internal` |
| `ACC_EXD_NOT_A_QUERY` | EXD-5.7 | `internal` |
| `ACC_EXD_RESOURCES_EXCEEDED` | EXD-6.4 | `result_limit` |
| `ACC_EXD_ENGINE_ERROR` | EXD-6.5 | `internal` |
| `REXE-01`, `REXE-02`, `REXE-03`, `REXE-04` (Menura) | EXD-6.1, EXD-6.2, EXD-2.5, EXD-4.6 | As in `behavior/request-path.md` |

## Test cases

| # | Case | Expected result | Rule |
|---|---|---|---|
| 1 | A binary with another DuckDB version | Does not start | EXD-2.2 |
| 2 | A query that tries to install or load an extension | Fails | EXD-2.3 |
| 3 | A plan with other time-zone data | `REXE-03`, without executing | EXD-2.5 |
| 4 | A query that tries to change the memory cap | Fails | EXD-3.3 |
| 5 | A query that tries to read a file outside the sources | Fails | EXD-3.2 |
| 6 | An attempt to write to a source | Fails | EXD-4.2 |
| 7 | Mergus publishes new data during a session | The session keeps reading the pinned version | EXD-4.4 |
| 7a | A project of Mergus v0.8.0, published by the `mergus` program itself: tables whose `physical` is `gold.<schema>.<table>__<hash>`; a query with columns, a `COUNT(*)` alone and a join of two of them | The rows a direct read of the physical tables gives | EXD-4.1, EXD-4.1b |
| 7b | A needed table whose `physical` holds a `"`, and one whose `physical` the catalog does not hold | The first is read; the second gives `ACC_EXD_SOURCE_UNAVAILABLE` | EXD-4.1b |
| 7c | A manifest table that no request needs and whose `physical` does not exist | The requests over the others succeed | EXD-4.1b |
| 7e | A needed `source` `"main"."a.b"`, and another `"a"."b"."c"` | The table `a.b` of the schema `main`, and the table `c` of the schema `b` under the database name `a` | EXD-4.1 |
| 8 | The version of a table does not match that of the plan | `REXE-04`; nothing in the cache | EXD-4.6 |
| 8a | A table partitioned by day, published twice so that its periods have different versions | It is read; the receipt states its `data_token` | EXD-4.6, RCP-2.3 |
| 8b | The version of one period is greater than the `snapshot_id` of the catalog, or is not a decimal integer | `REXE-04` | EXD-4.6 |
| 8c | A summary, whose versions are those of its base table | It is read | EXD-4.6 |
| 9 | A version outside the retention window | `ACC_EXD_VERSION_EXPIRED` | EXD-4.7 |
| 10 | A source declared DuckLake that is actually something else | `ACC_EXD_SOURCE_ENGINE_MISMATCH` | EXD-4.10 |
| 11 | A decimal parameter with 30 digits | Reaches the engine exact | EXD-5.2 |
| 12 | A value with quotes and a semicolon as a parameter | Treated as data | EXD-5.1 |
| 13 | A result of ten million rows | Memory of the main process stable | EXD-5.4 |
| 14 | One row over the maximum | `REXE-01` | EXD-6.1 |
| 15 | A query that exceeds the timeout | `REXE-02`; the engine stops working | EXD-6.2 |
| 16 | Cancellation of a query in progress | The engine stops in under 5 s | EXD-6.3 |
| 17 | A process that does not respond to cancellation | Terminated and replaced | EXD-6.3 |
| 18 | A query that exceeds memory and temporary disk | `ACC_EXD_RESOURCES_EXCEEDED`; the other processes are unaffected | EXD-6.4 |
| 19 | An engine error with a Menura prefix | That code is delivered | EXD-6.5 |
| 20 | An engine error without a prefix, with table names | `ACC_EXD_ENGINE_ERROR`, without the message | EXD-6.5, EXD-6.6 |
| 20a | A conversion error over the value `planted-7d1e` | Restricted log detail `duckdb: Conversion Error`; the value appears nowhere | EXD-6.6 |
| 20b | An engine message whose text before `: ` holds a digit or a quote | Restricted log detail `duckdb: unknown` | EXD-6.6 |
| 21 | The temporary directory after a process ends | Empty | EXD-3.5 |
| 22 | The Menura conformance suite through the executor | Every result matches | EXD-8.1 |
| 23 | Credentials in logs and errors | Do not appear | EXD-4.3 |
| 24 | A catalog `ducklake:<file>` with a local `data_path`, after Mergus commits a later snapshot | Read at the `snapshot_id` of the manifest | EXD-4.5 |
| 25 | The same catalog without `data_path` | Read with the data path of the catalog's metadata | EXD-4.5 |
| 26 | A request that needs a table of a catalog `ducklake:postgres:dbname=gold`, or with a `data_path` `s3://…` | `ACC_EXD_PIN_KIND_UNSUPPORTED`; the publication is adopted | EXD-2.4 |
| 27 | A `location` or a `data_path` that holds a `'` | Attached as a literal; the statement keeps its form | EXD-4.5 |
| 28 | A catalog `ducklake:sqlite:<file>` with a local `data_path`, after Mergus commits a later snapshot | Read at the `snapshot_id` of the manifest | EXD-2.4, EXD-4.5 |
| 29 | Mergus commits a snapshot to a `ducklake:sqlite:<file>` catalog while a worker holds it attached, between two requests | The commit succeeds; the next request still reads at its manifest's `snapshot_id` | EXD-2.4 |
| 30 | A DuckLake catalog of each supported form written by the DuckDB version that Mergus v0.7.0 pins, as its published examples hold it | Read by Accipiter's DuckDB at the `snapshot_id` of the manifest | EXD-2.4 |
| 31 | The extension binaries embedded on each platform of TEC-1.5 | `ducklake` and `sqlite` load with the signature check on; the loaded set is `icu`, `parquet`, `ducklake`, `sqlite` | EXD-2.4b |
| 32 | The pin of one extension for one platform, with `pin-extension` | Prints the SHA-256 of the decompressed file and writes nothing | EXD-2.4a |

## Open verification

- EXD-3.5: encryption of temporary files by DuckDB itself (volume encryption is asked of the deployment meanwhile).
