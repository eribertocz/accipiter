# Administration: principles and configuration

## Purpose

Who may administer Accipiter and through which channel; and how its configuration is written,
validated, reloaded and checked at start-up.

## Depends on

[`../identity/scopes-and-claims.md`](../identity/scopes-and-claims.md) (IDN-6.7), [`../limits/lanes-and-fairness.md`](../limits/lanes-and-fairness.md) (LIM-2.7), [`../../architecture/secrets-and-keys.md`](../../architecture/secrets-and-keys.md), [`../../executors/duckdb.md`](../../executors/duckdb.md) (EXD-2.2).

## ADM-1 Principles

- **ADM-1.1.** Administering requires `accipiter:admin`; seeing the status and cancelling requests of others, `accipiter:operate`; repeating, `accipiter:audit`. None of these functions exists in the MCP door or in the SQL door (IDN-6.7).
- **ADM-1.2.** Every administration action is recorded in the audit log as `admin`, with who did it, before it is applied, and with its outcome afterwards.
- **ADM-1.3.** Administration functions use the emergency lane (LIM-2.7).
- **ADM-1.4.** Accipiter is administered through the API door (`/v1/admin/…`) and through the command line `accipiter`. The command line, when it acts on a running Accipiter, uses the API with an access token: there is no local access that bypasses identity **[Default]**. **In 0.3.0** its syntax is `accipiter admin --server <address> --token-file <file> models <list | register <file> [--label <text>] | propose <version> | approve <version> | activate <version>>`. `<address>` is an `https://` address, or `http://` only to a loopback address or to `localhost`, which is then reached only at a loopback address (API-2.2a); the token is read from the file (one final line break removed) and never taken from an argument or an environment variable, nor printed. A 2xx answer prints its body as canonical JSON (RFC 8785) and one line break on standard output and exits 0. An error answer prints `<code>: <message>` from its problem document and exits 1. An unreachable server prints `ACC_INTERNAL: cannot reach the server` and exits 1. Usage follows ADM-2.13 (exit 2).
- **ADM-1.5.** Commands that do not touch a running Accipiter require no token: `check`, `identity explain`, `audit verify` and `receipt verify`. They only read local files.
- **ADM-1.6.** Accipiter has no screens: no route of any door answers `text/html`, and every answer of the API door has a media type that `doors/api/openapi.yaml` declares for its route and status (API-8).

## ADM-2 Configuration

- **ADM-2.1.** The configuration lives in TOML files. No configuration exists only in a database or is changed only through the API, except: the active model and its history, the warm plan, and the withdrawal and revocation marks.
- **ADM-2.2.** Secrets never go in configuration files: they are named with `secret:<name>`, or from 0.6.0 with the file that holds them (ADM-10.5), and read from the secrets store.
- **ADM-2.3.** An unknown key, an invalid value or a combination this specification forbids makes the configuration invalid. The error names the file, the key and the rule.
- **ADM-2.4.** **Check (`accipiter check`).** It validates the configuration (ADM-2.9, ADM-2.10) and reports as ADM-2.11 states. It serves no requests and modifies nothing.
- **ADM-2.4a.** With the option `--connect`, `accipiter check` also checks: issuers reachable and with keys, data stores, audit log, seals place, work storage, secrets store, active model and current publication. It modifies nothing. Once the configuration is valid, it prints one line per target, in this order, `ok <target>` or `FAIL <target> <code>`: `issuer <id>` for each issuer, `data_source <name>` for each data source, `audit_log`, `seals`, `work_storage`, `secrets`, `active_model`, `publication`. Every target is checked even after a failure; `<code>` is the code the rule of that check defines: `ACC_IDN_KEYS_UNAVAILABLE` for an issuer that cannot be reached or gives no usable key, the source-unavailable code of its executor for a data source (`ACC_EXD_SOURCE_UNAVAILABLE` for DuckDB), `ACC_AUD_UNAVAILABLE` for the audit log, `ACC_OPS_STORAGE_UNAVAILABLE` for the seals place and the work storage, `ACC_OPS_SECRETS_PERMISSIONS` or else `ACC_OPS_SECRET_INVALID` for the secrets store, `ACC_REC_NO_ACTIVE_MODEL` for the active model and `ACC_REC_NO_DATA_PUBLICATION` for the publication. Each check only reads. It exits 0 when every line is `ok`, 1 otherwise.
- **ADM-2.5.** **Reload.** `POST /v1/admin/config/reload` (ADM-7) reads the configuration files again and applies, without a restart, the keys of ADM-2.6. An invalid configuration MUST NOT replace the current one: the previous one is kept, an alarm is recorded and the reload answers with the error.
- **ADM-2.6.** Applied without a restart: issuers and their mapping tables, limits per user and per minute, quotas, allowed web origins, fields searchable by value and circuit breaker parameters. Requiring a restart: ports and TLS mode, number and memory of the worker processes, locations of the stores and the environment. **[Default]**
- **ADM-2.7.** Every reload is recorded with the hash of the previous configuration and of the new one.
- **ADM-2.8.** **Start-up.** When starting, Accipiter checks: a valid configuration; the engine version (EXD-2.2); the contract versions of the Mergus manifest it supports (0.3.0 reads `contract = "mergus_manifest"` with `contract_version = "1"`, the schema `schemas/mergus_manifest/v1` of Mergus, `VERSION` 1.0.0, at commit `d69708fd3ab479961c95923de346d6f1cbad10ba`; 0.4.0 reads the same contract at `VERSION` 1.3.0, the schema of Mergus release v0.7.0, commit `c0279481571c0c95d87bc5159cd49ab878b48c78`, which adds the optional members `catalogs[].data_path`, `tables[].definition` and `tables[].pii`: 0.4.0 accepts all three, uses `data_path` (EXD-4.5) and ignores `definition` and `pii`, which no rule of 0.4.0 reads; 0.6.0 reads the same contract at `VERSION` 1.4.0, the schema of Mergus release v0.8.0, commit `9989f3944adb52786f3e6400269cd0a18324c770`, which adds the optional members `base_manifest_id` and `source_commit`: 0.6.0 accepts both as strings and ignores them, and accepts every earlier minor version of `v1` as before; 0.9.0 reads the same contract at `VERSION` 1.5.0, the schema of Mergus release v0.9.1, commit `18500eee8b6f0ca7aefe2bed6f863f5e76606696`, which adds the optional member `tables[].fingerprint`: 0.9.0 accepts it as a string and ignores it; a manifest with any other member is not adopted, SES-6.4); and the availability of the audit log and the keys. If anything fails, it does not start, and the message says what failed: the checks run in the order above, the first failure prints `<code>: <message>` (the fixed message of ERR-1.10) on standard output, and the process exits 1. A configuration problem prints the report of ADM-2.11 instead.
- **ADM-2.9.** **Schema.** The keys of the configuration are those that the blocks of `reference/configuration.md` show; any other key is unknown. A value whose TOML type differs from the type of the value shown is invalid; an empty list shown accepts a list of strings. A key shown with a `secret:<name>` reference accepts only such a reference, and no other key accepts one. No key is required, and no value is checked beyond its type, before the version that implements the rule that requires or constrains it (RDM-4.3). Four tables take keys that the deployment names: `identity.issuers[].roles_map` and `identity.issuers[].attributes` accept any key with a string value; in `executors.clickhouse.sources` and `executors.duckdb.sources`, any name is a source, and each source follows the keys of the source shown. A table shown empty accepts no key until a rule defines its keys. The blocks of `engineering/conformance-suite.md` are conformance cases, not configuration.
- **ADM-2.9a.** **Required keys of 0.2.0.** **In 0.2.0** the required keys are `environment` (missing counts as `"production"`, PRI-3, and is not reported), `identity.resource`, and for each issuer `id`, `issuer`, `user_type`, `lane`, `advertise` and `max_scopes`; with the API door turned on, `doors.api.listen` and, outside development mode, `doors.api.tls.mode`. A missing required key is reported on its dotted key with `required`. `accipiter check` of a file without any `[identity]` reports `identity.resource` as `required`. From 0.6.0, ADM-10.12 gives a default to every required key of ADM-2.9a to ADM-2.9d that an installer does not write.
- **ADM-2.9b.** **Forms of values.** A value outside its enumeration or form (an `environment`, `user_type`, `sender_constraint` or `tls.mode` not listed; a `listen` that is not an address and port; a `forwarded_for_header` that is not a header name) is `value not allowed`. Constraint checks (IDN-2, IDN-12, API-2) run only when the files have no schema problem, and every constraint problem is reported. A problem line names the file that defines the key it reports; IDN-12.3 is reported on `identity.dev_issuer`. The example blocks of `reference/configuration.md` are checked against the schema only: some of their keys are `not yet available` in 0.2.0. **Byte sizes** are strings of an integer followed by one unit, `B`, `KB`, `MB`, `GB` or `TB`, powers of 1024 (`"512MB"` is 536870912 bytes), with no space and no fraction; anything else is `value not allowed`. **Counts and durations** (`timeout_seconds`, `max_rows`, `requests_per_minute`, `concurrent_requests`, `workers` and `worker_threads` of `[limits.defaults]`, and `audit.retention_days`) are integers of at least 1; 0 or a negative value is `value not allowed` (decision 0077).
- **ADM-2.9c.** **Keys of 0.3.0.** **In 0.3.0** these keys are also required: `storage.durable.url`, `storage.durable.credentials`, `storage.durable.max_bytes`, `storage.seals.url`, `storage.seals.credentials`, `storage.seals.max_bytes`, `storage.work.url`, `storage.work.credentials`, `storage.work.max_bytes`, `storage.local_temp.path`, `storage.local_temp.max_bytes`, `storage.s3.endpoint`, `storage.s3.region`, `secrets.directory`, `audit.retention_days`, `receipts.signing_key`, `mergus.catalog_url`, `mergus.credentials`, `mergus.environment`, and every key of `[limits.defaults]`. `audit.sealed_key` and `audit.seal_signing_key` become required in 0.5.0, with the encryption and the seals of the audit log (AUD-5, AUD-7), and `limits.total_memory_budget` is read from 0.9.0 and never required (LIM-2.6, decision 0128); until then they are accepted and not read (decision 0107). In 0.3.0 one lane serves every request with the general limits (RDM-4.3), so `[limits.lanes.*]`, `[limits.circuit_breaker]`, `[cache]`, `[jobs]`, `[discover]`, `[sessions]`, `[doors.mcp]`, `[doors.sql]`, `[executors.clickhouse]` and `[audit.forward]` are `not yet available`; `doors.api.tls.mode = "direct"` becomes available, its key read from the secrets directory (API-2.2, OPS-4.1); with it, `doors.api.tls.certificate` and `doors.api.tls.private_key` are required, and with `"upstream"` they are not read. So does `[identity.issuers.introspection]` (IDN-9.5).
- **ADM-2.9d.** **Keys of 0.4.0.** **In 0.4.0** `[sessions]` becomes available and `sessions.signing_key` is required (SES-2.3, SES-2.9); `sessions.max_duration_seconds` above 86400, or `sessions.default_duration_seconds` above `sessions.max_duration_seconds`, is `value not allowed` (SES-3.6); `deployment.closed_sessions_poll_seconds` is a count of at least 1 like the counts and durations above, and 0 or a negative value is `value not allowed` (OPS-3.3).
- **ADM-2.9e.** **Keys of 0.9.0.** **In 0.9.0** `[limits.lanes.screen]`, `[limits.lanes.external]`, `[limits.lanes.agents]`, `[[limits.overrides]]`, `[limits.circuit_breaker]`, `identity.issuers[].agent_clients` and `max_concurrent_queries` of a source become available, and no key is required. The number of every key of `[limits]` and of its tables, and `deployment.expected_replicas`, is an integer of at least 1, like the counts and durations above, with these upper bounds: `queue_length` 100000, `queue_wait_seconds` 86400, `daily_quota_seconds` 86400000, `failures_to_open` 1000, `probe_interval_seconds` 3600; LIM-7.3 and LIM-10.2 state two ranges more. `lane` of an entry of `[[limits.overrides]]` is `screen`, `external` or `agents`. A value outside its range is `value not allowed`. `deployment.expected_replicas` is 1 when absent, whatever the places are.
- **ADM-2.10.** **Files.** Every command that reads the configuration takes it with `--config <path>`, which MAY be repeated. The files are read in the order given. A key defined in more than one file is invalid. Without `--config`, the configuration is invalid.
- **ADM-2.11.** **Report.** Every line of a report goes to standard output. A valid configuration makes `accipiter check` print `ok` and exit with status 0. An invalid one makes it print one line per problem, then the line `ACC_ADM_CONFIG_INVALID`, and exit with status 1. A problem line is `<file>: <key>: <message> (<rule>)`. `<file>` is the path as given; `<key>` is the dotted path of the key, with the index of an array of tables in brackets (`identity.issuers[0].audience`); `<message>` is a fixed text of the table below; `<rule>` is the rule broken. Where there is no file or no key, it is written `-`. Lines are ordered by file, in the order given, then by key. No value of the configuration is ever printed (ERR-1.5). A rule of a later version that constrains a value adds its message to the table.
- **ADM-2.11a.** **The line, and what to write (from 0.10.0).** A problem that a line of a file has is reported as `<file>:<line>: <key>: <message> (<rule>)`, where `<line>`, from 1, is the line where the key is written; for `not valid TOML`, the line where reading stopped. A problem of something that is absent, or of no file, has no `:<line>`. The order of ADM-2.11 does not change. Two messages also say what to write: `unknown key` goes on with `, expected one of: <keys>`, the keys that its table accepts in this version, in alphabetical order and separated by `, `, unless the table accepts none; and `value not allowed` goes on in the same way with the values, when the key accepts a closed list of them. Both lists come from the schema in use (ADM-2.9): none names a form of an earlier version (RDM-9.1).
- **ADM-2.12.** **Commands not yet available.** Before 1.0.0, a command or option that the version does not offer yet prints `ACC_NOT_YET_AVAILABLE: <command> arrives in <version>` and exits with status 1 (RDM-4.1). The versions are: `serve` 0.2.0, `identity explain` 0.2.0, `check --connect` 0.3.0, `admin` 0.3.0, `audit verify` 0.5.0 and `receipt verify` 0.6.0. A configuration key whose function the running build does not offer yet is a configuration problem with the message `not yet available`, so that a protection the configuration asks for is never silently ignored. So are `doors.api.batch_max_requests` and `doors.api.batch_result_ttl_seconds`, which arrive with the batches in 0.11.0, and `doors.api.buffer_before_first_byte` and `doors.api.request_status_ttl_seconds`, whose values are fixed until 0.11.0 (API-3.5, API-6.4); no version before 0.10.0 read any of the four, nor said so. A door that the build does not offer yet is so only when it is turned on: `doors.sql.enabled = true` is `not yet available` (`doors.mcp.enabled = true` was, before 0.10.0), and with `false`, or without the key, the other keys of its table are checked in form and not read.
- **ADM-2.13.** **Usage.** A command or option that the command line does not know, or a missing argument, prints `ACC_ADM_USAGE_INVALID: <command>`, where `<command>` is the command that was being read or `accipiter`, followed by the line `commands: serve, check, identity explain, audit verify, receipt verify, admin`, and exits with status 2. From 0.6.0 that line ends with `, probe, backup verify, --version` (ADM-10). It never repeats the argument it did not understand.

## Fields, configuration and codes

| Code | Rule | Class |
|---|---|---|
| `ACC_ADM_CONFIG_INVALID` | ADM-2.3, ADM-2.5, ADM-2.11 | `invalid_request` |
| `ACC_ADM_USAGE_INVALID` | ADM-2.13 | `invalid_request` |

Messages of a configuration report (ADM-2.11):

| Message | Rule |
|---|---|
| `no configuration file` | ADM-2.10 |
| `cannot be read` | ADM-2.10 |
| `not valid TOML` | ADM-2.3 |
| `unknown key`, from 0.10.0 with what to write (ADM-2.11a) | ADM-2.3 |
| `wrong type, expected <type>`, with `<type>` one of `string`, `integer`, `float`, `boolean`, `list`, `table` | ADM-2.9 |
| `secret reference required` | ADM-2.2 |
| `secret reference not allowed` | ADM-2.2 |
| `defined in more than one file`, reported on each file after the first | ADM-2.10 |
| `not a scope of the service`, for an entry of `max_scopes` | IDN-6.1 |
| `scope not allowed for an external issuer` | IDN-2.6 |
| `issuer address declared twice` | IDN-2.7 |
| `issuer identifier declared twice` | IDN-2.7 |
| `not yet available`, for a key whose function the running build does not offer yet | ADM-2.12 |
| `HTTPS required` | IDN-2.4 |
| `algorithm not allowed` | IDN-3.4 |
| `clock tolerance above 300 seconds` | IDN-3.8 |
| `identifier longer than 32 characters` | IDN-7.6 |
| `machine clients not allowed for an external issuer` | IDN-8.3 |
| `development issuer not allowed in production` | IDN-12.3 |
| `wildcard origin not allowed` | API-2.6 |
| `row maximum not below 2^32` | RCP-3.3a |
| `required` | ADM-2.9 |
| `value not allowed` | ADM-2.3 |
| `HTTPS required`, also for `identity.resource` that is not the address of API-2.2a and, outside development mode, for an issuer's `issuer`, `jwks_uri` and `introspection.endpoint` that IDN-2.4c does not accept | IDN-2.4, IDN-2.4c, IDN-11.2, API-2.2a |
| `development mode listens only on the local interface`, on `doors.api.listen` | IDN-12.4 |
| `plain HTTP listens only on the local interface`, on the address of each door that listens elsewhere | API-2.2a |
| `value not allowed`, on `doors.api.tls`, with plain HTTP on one computer | API-2.2a |

## Test cases

| # | Case | Expected result | Rule |
|---|---|---|---|
| 1 | An administration function through MCP or SQL | Does not exist | ADM-1.1 |
| 2 | An administration action with the audit log down | Not applied | ADM-1.2 |
| 3 | `accipiter admin` with no token | 401 | ADM-1.4 |
| 4 | A configuration with a misspelled key | Invalid; the error names the key | ADM-2.3 |
| 5 | A secret written in the file instead of `secret:` | Invalid configuration | ADM-2.2 |
| 6 | Reload of an invalid configuration | The previous one stays; alarm | ADM-2.5 |
| 7 | A reload that adds an issuer | Its tokens are accepted without a restart | ADM-2.6 |
| 8 | `accipiter check --connect` with an issuer down | Reports it; modifies nothing | ADM-2.4a |
| 9 | `accipiter check` without `--config` | `-: -: no configuration file (ADM-2.10)`; status 1 | ADM-2.10, ADM-2.11 |
| 10 | The same key in two files | `defined in more than one file` on the second file | ADM-2.10 |
| 11 | A number where the reference shows a string | `wrong type, expected string` | ADM-2.9 |
| 12 | `secret:<name>` in a key the reference shows without one | `secret reference not allowed` | ADM-2.2, ADM-2.9 |
| 13 | An invalid configuration holding a secret value | The value does not appear in the output | ADM-2.11 |
| 14 | A valid configuration | `ok`; status 0 | ADM-2.4, ADM-2.11 |
| 15 | `accipiter serve` in 0.1.0 | `ACC_NOT_YET_AVAILABLE: serve arrives in 0.2.0`; status 1 | ADM-2.12 |
| 16 | `accipiter chek` | `ACC_ADM_USAGE_INVALID: accipiter` and the list of commands; status 2 | ADM-2.13 |
| 17 | `doors.mcp.enabled = true` in 0.9.0; `false`, with other keys of its table | `not yet available`; `ok` | ADM-2.12 |
| 18 | A misspelled key on the line 7 of a file | `<file>:7: <key>: unknown key, expected one of: …`, with every key of its table and nothing else | ADM-2.11a |
| 19 | A key that is absent and required | `<file>: <key>: required`, or `-` where there is no file, with no line | ADM-2.11, ADM-2.11a |
