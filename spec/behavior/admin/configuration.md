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
- **ADM-1.4.** Accipiter is administered through the API door (`/v1/admin/…`) and through the command line `accipiter`. The command line, when it acts on a running Accipiter, uses the API with an access token: there is no local access that bypasses identity **[Default]**.
- **ADM-1.5.** Commands that do not touch a running Accipiter require no token: `check`, `identity explain`, `audit verify` and `receipt verify`. They only read local files.
- **ADM-1.6.** Accipiter has no screens.

## ADM-2 Configuration

- **ADM-2.1.** The configuration lives in TOML files. No configuration exists only in a database or is changed only through the API, except: the active model and its history, the warm plan, and the withdrawal and revocation marks.
- **ADM-2.2.** Secrets never go in configuration files: they are named with `secret:<name>` and read from the secrets store.
- **ADM-2.3.** An unknown key, an invalid value or a combination this specification forbids makes the configuration invalid. The error names the file, the key and the rule.
- **ADM-2.4.** **Check (`accipiter check`).** It validates the configuration and, with the option `--connect`, also checks: issuers reachable and with keys, data stores, audit log, seals place, work storage, secrets store, active model and current publication. It serves no requests and modifies nothing.
- **ADM-2.5.** **Reload.** Accipiter MAY reload the configuration without restarting. An invalid configuration MUST NOT replace the current one: the previous one is kept, an alarm is recorded and the reload answers with the error.
- **ADM-2.6.** Applied without a restart: issuers and their mapping tables, limits per user and per minute, quotas, allowed web origins, fields searchable by value and circuit breaker parameters. Requiring a restart: ports and TLS mode, number and memory of the worker processes, locations of the stores and the environment. **[Default]**
- **ADM-2.7.** Every reload is recorded with the hash of the previous configuration and of the new one.
- **ADM-2.8.** **Start-up.** When starting, Accipiter checks: a valid configuration; the engine version (EXD-2.2); the contract versions of the Mergus manifest it supports; and the availability of the audit log and the keys. If anything fails, it does not start, and the message says what failed.

## Fields, configuration and codes

| Code | Rule | Class |
|---|---|---|
| `ACC_ADM_CONFIG_INVALID` | ADM-2.3, ADM-2.5 | `invalid_request` |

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
| 8 | `accipiter check --connect` with an issuer down | Reports it; modifies nothing | ADM-2.4 |
