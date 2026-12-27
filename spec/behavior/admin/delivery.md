# Administration: installed by a platform installer

## Purpose

What the programs of Accipiter do so that `ornis`, the installer of the platform, can configure,
start, watch, stop and check them knowing only the release sheet (delivery contract C6 1.0 of
`ornis`, `DLV-6` to `DLV-11`). How the release files are built is CIN-4.8.

## Depends on

[`configuration.md`](configuration.md) (ADM-2), [`operations.md`](operations.md) (ADM-8, ADM-9), [`../../architecture/secrets-and-keys.md`](../../architecture/secrets-and-keys.md) (OPS-4), [`../../architecture/storage.md`](../../architecture/storage.md) (OPS-2.8), [`../../doors/api/transport.md`](../../doors/api/transport.md) (API-2), [`../audit/reading-and-expiry.md`](../audit/reading-and-expiry.md) (AUD-8.4a), [`../../engineering/continuous-integration.md`](../../engineering/continuous-integration.md) (CIN-4.8).

## ADM-10 What an installer relies on

- **ADM-10.1.** **Version.** `accipiter --version` prints one line, `accipiter <version>`, with the version of the workspace, and exits with status 0. It reads no configuration.
- **ADM-10.2.** **Probe.** `accipiter probe --config <file>` (repeatable, ADM-2.10) reads the configuration, asks `GET /readyz` of the API door it declares, and exits with status 0 when the answer is 200 and with status 1 in every other case: an invalid configuration, the door turned off, no connection, another status, or no answer within 4 seconds of the start of the command, the reading of the configuration included. It prints nothing. It connects to the address and port of the door; an unspecified address (`0.0.0.0`, `[::]`) is replaced by the loopback address of its family. With `doors.api.tls.mode = "direct"` it uses TLS and does not verify the certificate, because it sends no secret and reads only a status code. It reads no secret and writes nothing.
- **ADM-10.3.** **Stop.** `accipiter serve` stops on SIGTERM or SIGINT on Linux and macOS, and on `CTRL_BREAK_EVENT` or `CTRL_C_EVENT` on Windows. It stops accepting connections, gives the requests in progress up to 20 seconds, cancels the rest, stops its worker processes, closes its chain (AUD-6.4), issues a seal and exits with status 0. The whole stop takes at most 30 seconds, the `stop_seconds` of the release sheet. A second signal changes nothing. Until ADM-8.1 arrives there is no `ACC_ADM_DRAINING`: a new connection is refused.
- **ADM-10.4.** **Log lines.** Every line `accipiter serve` writes, on either stream, is one JSON object in UTF-8 with at least `timestamp` (RFC 3339, UTC), `level` (`error`, `warn`, `info`, `debug` or `trace`) and `message`; no other text is written, start-up failures included. A usage error (ADM-2.13) comes before the service exists and keeps its text and status 2. Standard output carries the life of the process: `started`, `stopping`, `stopped`, and for a start-up failure one `error` line per line of the report, whose `message` is that line (ADM-2.11). Standard error carries the restricted technical log (OPS-5.3): each line keeps its members and gains `timestamp`, equal to `time`, `level` `error`, and `message`, equal to `code`. No line holds what OPS-5.2 forbids.
- **ADM-10.5.** **Secret from a file.** Every key that accepts `secret:<name>` (ADM-2.2) also accepts the table `{ file = "<absolute path>" }`, with that one member. The file holds what OPS-4.1a states for the use, and the file, not its directory, passes the permission check of OPS-4.1. A path that is not absolute is `value not allowed`. `secrets.directory` is required only when a key uses `secret:<name>`. `accipiter check` also reads every secret file and checks its content for its use, with the codes of start-up (OPS-4.1, OPS-4.1a), and names the key, never a content: one problem line `<file>: <key>: <code> (<rule>)` (ADM-2.11), with the code and rule of OPS-4.1 or OPS-4.1a.
- **ADM-10.6.** **Generated keys.** A signing key and an encryption key are also accepted as 64 hexadecimal digits, the 32 bytes an installer generated: for an encryption key they are the key, and for a signing key the Ed25519 private key (the seed of RFC 8032). The comparisons of OPS-4.3a and the `kid` of each key are those of the same key in its other form.
- **ADM-10.7.** **Listening address in two keys.** `doors.api.listen_address` (an IP address) and `doors.api.listen_port` (1 to 65535) together replace `doors.api.listen`. Both or neither are present; `listen` together with either is `value not allowed` on `doors.api.listen`; one without the other is `required` on the missing one. The rules of `listen` apply to the pair. `doors.api.tls.private_key` also accepts an absolute path as a string, with the meaning of `{ file = "<path>" }`.
- **ADM-10.8.** **Places as paths.** `storage.durable.url`, `storage.seals.url` and `storage.work.url` also accept an absolute path of the platform, with the meaning of the `file://` address of that directory (OPS-2.8).
- **ADM-10.9.** **Checking a stopped copy.** `accipiter backup verify --config <file> --source <directory> [--keys <file>]` checks a copy made while Accipiter was stopped. `<directory>` holds `durable/` and `seals/`, each with the content of that place at its root. It runs the checks of AUD-8.3a over every period the copy holds, without the seal copy and the time-stamp services, and also reads every object of both directories whose form Accipiter defines. The trusted public seal keys are that of `audit.seal_signing_key` and, with `--keys`, those of that set (AUD-8.4a); the keys inside the copy are never trusted. It prints and exits as AUD-8.4a states; an object that cannot be read or has another form prints `ACC_AUD_UNAVAILABLE` and exits with status 1. An object in a folder that Accipiter does not write is only read. A `--keys` file that is not a key set is a usage error (ADM-2.13). From the configuration it uses only that key. It opens no network connection, takes no lock, does not touch the configured places and writes nothing.
- **ADM-10.10.** **Exit codes.** `accipiter` exits only with the statuses its commands state: 0, success; 1, the command failed or found a problem; 2, usage (ADM-2.13). A command that states another status lists it in the release sheet.
- **ADM-10.11.** **Nothing outside its places.** `accipiter serve` writes only in the places of `[storage]`, `storage.local_temp.path` included, and works with its own directory read-only.
- **ADM-10.12.** **A default for every other key.** From 0.6.0, a configuration that holds only the keys an installer writes is valid and starts: `identity.resource`; the `id`, `issuer`, `roles_claim` and `max_scopes` of each issuer; the address, port, certificate and key of the API door; `identity.tls_trust_bundle`; the four places as local directories; and the generated keys. The keys that ADM-2.9a to ADM-2.9d require and that are not in that list take the default of the table "Defaults" below when absent. A key that is present keeps its rules. `storage.s3.endpoint` and `storage.s3.region` are required only when a place or the Mergus catalog is an `s3://` address. At start, one `info` log line (ADM-10.4) names every key that took a default of the group "choices of the company", with its value, in the order of the table: `default values: business_time_zone = "UTC", audit.retention_days = 1825`. There is no line when none did.
- **ADM-10.13.** **Mergus catalog in a local directory.** `mergus.catalog_url` also accepts the address `file:///<absolute path>` or the absolute path of a local directory, without `mergus.credentials`. The directory is the catalog root, read with the same keys, forms and checks as an object store (SES-6.1 to SES-6.8). Accipiter only reads it. A directory that is missing or cannot be read counts as a catalog that does not answer. The section `[mergus]` may be absent: the replica then starts, is ready (API-9.2a) and has no adopted publication, so data requests answer `ACC_REC_NO_DATA_PUBLICATION`. With `s3://`, `mergus.credentials` stays required; with a local directory, its presence is `value not allowed`, as for a local place (OPS-2.8). Without `[mergus]`, `accipiter check --connect` prints `FAIL publication ACC_REC_NO_DATA_PUBLICATION` (ADM-2.4a).
- **ADM-10.14.** **The place of Mergus (from 0.7.0).** `mergus.location` takes the same location as the `location` of `[gold]` in Mergus, with the forms, the credentials and the checks of `mergus.catalog_url` (ADM-10.13). The catalog root is then `catalog/` under it, where Mergus writes it (its MG-REQ-0245.1). It lets an installer give both modules one same value. Of the two keys, `[mergus]` has exactly one: with both, `mergus.location` is `value not allowed`; with neither, `mergus.catalog_url` is `required`.
- **ADM-10.15.** **What C6 1.2 adds (from 0.10.0).** `storage.seals_copy.url` also accepts an absolute path, as the places of ADM-10.8. The release sheet declares C6 `1.2` with `issuer_keys.machine_clients`, `issuer_keys.agent_clients` and `outside_place`, whose key is `storage.seals_copy.url`, if the last published `ornis-delivery` knows `1.2` when the version is tagged; otherwise it declares `1.1`, as 0.9.0 does, and nothing else changes.

## Defaults

The values of ADM-10.12, all **[Default]**.

| Group | Key | Default |
|---|---|---|
| Choices of the company | `business_time_zone` | `"UTC"` |
| Choices of the company | `audit.retention_days` | `1825` (five years) |
| Issuer | `user_type`, `lane`, `advertise` | `"internal"`, `"screen"`, `true` |
| API door | `doors.api.enabled` | `true` when `listen_address` and `listen_port` are declared (ADM-10.7); `false` otherwise, with `listen` too: whoever writes it opens the door with `enabled` (PRI-3) |
| API door | `doors.api.tls.mode` | `"direct"` when `certificate` and `private_key` are present; otherwise it stays required |
| Installation | `deployment.expected_replicas`; before 0.9.0, only with a local place | `1` |
| Mergus | `mergus.environment` | `"prod"` |
| Size caps | `max_bytes` of `storage.durable`, `storage.seals`, `storage.work`, `storage.local_temp` | `"50GB"`, `"5GB"`, `"50GB"`, `"20GB"` |
| Limits | `limits.defaults`: `timeout_seconds`, `max_rows`, `max_result_bytes`, `requests_per_minute`, `concurrent_requests` | `30`, `1000000`, `"512MB"`, `120`, `8` |
| Limits | `limits.defaults`: `workers`, `worker_memory`, `worker_threads`, `worker_temp` | `2`, `"1GB"`, `2`, `"4GB"` |

## Test cases

| # | Case | Expected result | Rule |
|---|---|---|---|
| 1 | `accipiter --version` with no configuration | `accipiter <version>`; status 0 | ADM-10.1 |
| 2 | `probe` of a ready replica, in `upstream` and in `direct` mode | Status 0, nothing printed | ADM-10.2 |
| 3 | `probe` of a stopped replica, of one that answers 503, and of a listener that never answers | Status 1; the wait for an answer that never comes ends 4 seconds after the command starts | ADM-10.2 |
| 4 | SIGTERM (on Windows, `CTRL_BREAK_EVENT`) with a request in progress that ends in 1 second | The request is answered; status 0; the chain has its final record and a seal covers it | ADM-10.3 |
| 5 | The same with a request that never ends | Status 0 within 30 seconds | ADM-10.3 |
| 6 | Every line of both streams during a start, a failed request and a stop | One JSON object with `timestamp`, `level` and `message` | ADM-10.4 |
| 7 | `serve` with an invalid configuration | Only JSON lines, each `error`; status 1 | ADM-10.4 |
| 8 | A configuration whose secrets are all `{ file = … }`, without `secrets.directory` | Starts | ADM-10.5 |
| 9 | `{ file = "relative" }`; a secret file readable by others; one with content of another use | `value not allowed`; `ACC_OPS_SECRETS_PERMISSIONS`; `ACC_OPS_SECRET_INVALID`; no content is printed | ADM-10.5 |
| 10 | Keys given as 64 hexadecimal digits, and the same signing key in PEM for another use | Starts with the first; the second is `ACC_OPS_KEY_REUSED` | ADM-10.6 |
| 11 | `listen_address` and `listen_port`; `listen` with `listen_port`; `listen_address` alone | Listens there; `value not allowed`; `required` | ADM-10.7 |
| 12 | The three places given as absolute paths | The same places as their `file://` addresses | ADM-10.8 |
| 13 | `backup verify` of a good copy, of one with a changed audit block, and of one without a sealed block | `intact`, status 0; `ACC_AUD_INTEGRITY_BROKEN`, status 1, for both | ADM-10.9 |
| 14 | `backup verify` while the replica runs, with the network off | The same answer; the running places are unchanged | ADM-10.9 |
| 15 | Every command, with success, a problem and wrong usage | Status 0, 1 and 2 | ADM-10.10 |
| 16 | A run with the program directory read-only | It serves; no file appears outside the declared places | ADM-10.11 |
| 17 | A configuration with only the keys of ADM-10.12 | `check` prints `ok`; `serve` starts and `/readyz` answers 200; the log names the time zone and the retention | ADM-10.12 |
| 17a | A 0.5.1 configuration with `doors.api.listen` and no `doors.api.enabled` | Valid; the door stays off | ADM-10.12 |
| 18 | The same with `max_rows = 0`, and with `doors.api.tls.certificate` but no key | `value not allowed`; `required` on `doors.api.tls.mode` | ADM-10.12 |
| 19 | A Mergus catalog published in a local directory, then a new publication | The first is adopted at start and the second at the next read of the pointer | ADM-10.13 |
| 20 | No section `[mergus]`, with an active model | Ready; a data request answers `ACC_REC_NO_DATA_PUBLICATION` | ADM-10.13 |
| 21 | Every place, the catalog and the data on local disk, with no object store reachable | A query is answered with its receipt | ADM-10.12, ADM-10.13 |
| 22 | `mergus.location` = `/srv/gold`, `/srv/gold/` and `s3://gold`, with a publication of Mergus under `catalog/` | Adopted, as with `mergus.catalog_url` set to that place followed by `/catalog` | ADM-10.14 |
| 23 | `[mergus]` with both keys; with neither | `value not allowed` on `mergus.location`; `required` on `mergus.catalog_url` | ADM-10.14 |
