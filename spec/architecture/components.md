# Components

## Purpose

The crates of Accipiter, the single responsibility of each one, and the only direction in which
they may depend on each other.

## Depends on

[`../02-principles.md`](../02-principles.md) (PRI-11), [`../engineering/standards.md`](../engineering/standards.md).

## ENG-1 One responsibility per component

- **ENG-1.1.** Each crate has one responsibility, listed in ENG-2.
- **ENG-1.2.** Each module and each file has one responsibility, stated in its first documentation comment. A file whose description needs "and" MUST be split.
- **ENG-1.3.** Data types live apart from the logic that transforms them.
- **ENG-1.4.** **Sensitive things live in one place.** Only `accipiter-identity` reads access tokens. Only `accipiter-receipt` uses the receipt signing key. Only `accipiter-session` uses the session ticket key. Only `accipiter-audit` uses the audit log and seal keys. Only the executor crates talk to data stores. Only `accipiter-semantic` calls Menura.
- **ENG-1.5.** Engine-specific code (DuckDB, ClickHouse) exists only in that engine's executor crate. No other crate names an engine, with one exception: a type of `accipiter-contracts` MAY name an engine when the name is a value that a contract defines, such as the `engine.dialect` of a receipt. It holds no engine-specific code. Each file with such a type is listed, one by one, in the allowed places of the `boundaries` check.
- **ENG-1.6.** Protocol-specific code (HTTP, MCP, Arrow Flight SQL) exists only in that protocol's door crate. What the API door and the MCP door do alike with HTTP is in `accipiter-http`, from 0.10.0: listening, TLS, connections and their limits, headers of a response, the place of the token, the brake, the answers of identity and its metadata, the form of an error and the cut of a slow client. It knows no route and no tool. What both doors do alike with a function, whatever its protocol, is in `accipiter-functions`, from 0.10.0: reading and checking its input, and writing its document and the values of a result. It knows no HTTP. One exception: `accipiter-identity` MAY use an outbound HTTPS client, and only to read the documents and keys of issuers (IDN-2.4, IDN-4) and to call introspection (IDN-9). It serves no protocol. A second exception: `accipiter-program` MAY use the same outbound HTTPS client libraries, only for the command `accipiter admin`, which calls the API door of a running Accipiter (ADM-1.4), and for the OTLP export of telemetry (OPS-5.1). A third exception: `accipiter-storage` MAY use the same libraries, only for its S3 client (TEC-4.3, OPS-2).

## ENG-2 Crates and dependency direction

```
contracts ← ports ← { identity, session, semantic, limits, cache, receipt, audit,
                      catalog, jobs, storage, executor-duckdb, executor-clickhouse }
contracts ← ports ← core
core ← { http, functions } ← { door-api, door-mcp }
core ← { door-api, door-mcp, door-sql }
{ all } ← program
executor-duckdb ← worker  (binary of the worker processes)
windows-acl ← storage  (Windows targets only)
{ contracts, ports } ← conformance
{ all shipped libraries } ← benchmarks
```

| Crate | Single responsibility |
|---|---|
| `accipiter-contracts` | Types and schemas of the `accipiter.*` contracts (CON-1.2) |
| `accipiter-ports` | The interfaces between the core and each component, plus the clock and randomness |
| `accipiter-identity` | Validate access tokens and produce the identity |
| `accipiter-session` | Session tickets and adoption of publications, including reading the Mergus catalog |
| `accipiter-semantic` | Call Menura through its public functions; the model registry and the active-model pointer |
| `accipiter-limits` | Lanes, queues, quotas and circuit breakers |
| `accipiter-cache` | The two cache tiers |
| `accipiter-receipt` | Build, sign and verify receipts; the result fingerprint |
| `accipiter-audit` | Record, chain, seal and verify the audit log |
| `accipiter-catalog` | Discover |
| `accipiter-jobs` | Jobs |
| `accipiter-storage` | Storage places (OPS-2) and the secrets directory, with its permission check (OPS-4.1, TEC-1.7) |
| `accipiter-windows-acl` | Read the access control list of a path on Windows; the one crate with `unsafe` (ENG-3.1, decision 0064) |
| `accipiter-executor-duckdb` | DuckDB executor and its worker processes |
| `accipiter-executor-clickhouse` | ClickHouse executor |
| `accipiter-core` | The request path, using only the interfaces of `ports` |
| `accipiter-http` | Serve HTTP for the doors that use it (ENG-1.6) |
| `accipiter-functions` | Translate the documents of each function for the doors that share them (ENG-1.6) |
| `accipiter-door-api`, `accipiter-door-mcp`, `accipiter-door-sql` | One door each |
| `accipiter-program` | Configuration, start-up, command line and the OTLP export of telemetry (binary `accipiter`) |
| `accipiter-worker` | Binary of one worker process |
| `accipiter-conformance`, `accipiter-benchmarks` | Test tooling; never shipped |

A crate enters the workspace with the first version that gives it a component (RDM-2); until then
it does not exist, not even empty.

- **ENG-2.1.** Dependencies point in one direction only, as in the diagram. Cycles are forbidden. A test of the workspace dependency graph checks it.
- **ENG-2.2.** `accipiter-core` depends only on `contracts` and `ports`. It knows no concrete component: the program wires the components into it at start-up.
- **ENG-2.3.** A door depends only on `core` and `contracts`, and the API and MCP doors also on `http` and `functions`, which depend only on `core` and `contracts`. No door depends on another. No door calls a data store, the cache or the audit log.
- **ENG-2.4.** Components do not depend on each other: each depends only on `contracts` and `ports`. What one needs from another, the core requests. `accipiter-windows-acl` is not a component: it depends on no crate of the workspace, and only `accipiter-storage` depends on it, on Windows.
- **ENG-2.5.** Only `accipiter-semantic` depends on `menura-core`, and only on its public functions. A change of Menura version touches one crate.
- **ENG-2.6.** The internals of each crate are private (`pub(crate)`); a crate exports only what its interface needs. The `lint` check denies the lint `unreachable_pub`, so that an item marked public but not reachable from outside its crate fails the build.
- **ENG-2.7.** No interface is added without a second real implementation, except at the boundaries this specification defines: each component of the core, each executor, each door, the clock, randomness and storage. Those have an interface from the start.
- **ENG-2.8.** **Arrows.** `A ← B` means that `B` depends on `A`. The worker binary depends on `accipiter-executor-duckdb`, never the reverse. The test tooling is never a dependency of a shipped crate: `accipiter-conformance` depends only on `contracts` and `ports`, and drives the binary `accipiter` from outside (CFS-1.1); `accipiter-benchmarks` MAY depend on any shipped library.

## Test cases

| # | Case | Expected result | Rule |
|---|---|---|---|
| 1 | A door that imports `accipiter-cache` | The graph test fails | ENG-2.3 |
| 2 | `accipiter-core` importing `accipiter-executor-duckdb` | The graph test fails | ENG-2.2 |
| 3 | A crate other than `accipiter-semantic` importing `menura-core` | The graph test fails | ENG-2.5 |
| 4 | A cycle between two crates | The graph test fails | ENG-2.1 |
| 5 | A crate outside the executors that names `duckdb` or `clickhouse` | The check fails | ENG-1.5 |
