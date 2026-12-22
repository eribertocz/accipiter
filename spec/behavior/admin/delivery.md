# Administration: installed by a platform installer

## Purpose

What the programs of Accipiter do so that `ornis`, the installer of the platform, can configure,
start, watch, stop and check them knowing only the release sheet (delivery contract C6 1.0 of
`ornis`, `DLV-6` to `DLV-11`). How the release files are built is CIN-4.8.

## Depends on

[`configuration.md`](configuration.md) (ADM-2), [`operations.md`](operations.md) (ADM-8, ADM-9), [`../../architecture/secrets-and-keys.md`](../../architecture/secrets-and-keys.md) (OPS-4), [`../../architecture/storage.md`](../../architecture/storage.md) (OPS-2.8), [`../../doors/api/transport.md`](../../doors/api/transport.md) (API-2), [`../audit/reading-and-expiry.md`](../audit/reading-and-expiry.md) (AUD-8.4a), [`../../engineering/continuous-integration.md`](../../engineering/continuous-integration.md) (CIN-4.8).

## ADM-10 What an installer relies on

- **ADM-10.1.** **Version.** `accipiter --version` prints one line, `accipiter <version>`, with the version of the workspace, and exits with status 0. It reads no configuration.
- **ADM-10.2.** **Probe.** `accipiter probe --config <file>` (repeatable, ADM-2.10) reads the configuration, asks `GET /readyz` of the API door it declares, and exits with status 0 when the answer is 200 and with status 1 in every other case: an invalid configuration, the door turned off, no connection, another status, or no answer within 4 seconds in total. It prints nothing. It connects to the address and port of the door; an unspecified address (`0.0.0.0`, `[::]`) is replaced by the loopback address of its family. With `doors.api.tls.mode = "direct"` it uses TLS and does not verify the certificate, because it sends no secret and reads only a status code. It reads no secret and writes nothing.
- **ADM-10.3.** **Stop.** `accipiter serve` stops on SIGTERM or SIGINT on Linux and macOS, and on `CTRL_BREAK_EVENT` or `CTRL_C_EVENT` on Windows. It stops accepting connections, gives the requests in progress up to 20 seconds, cancels the rest, stops its worker processes, closes its chain (AUD-6.4), issues a seal and exits with status 0. The whole stop takes at most 30 seconds, the `stop_seconds` of the release sheet. A second signal changes nothing. Until ADM-8.1 arrives there is no `ACC_ADM_DRAINING`: a new connection is refused.
- **ADM-10.4.** **Log lines.** Every line `accipiter serve` writes, on either stream, is one JSON object in UTF-8 with at least `timestamp` (RFC 3339, UTC), `level` (`error`, `warn`, `info`, `debug` or `trace`) and `message`; no other text is written, start-up failures included. Standard output carries the life of the process: `started`, `stopping`, `stopped`, and for a start-up failure one `error` line per line of the report, whose `message` is that line (ADM-2.11). Standard error carries the restricted technical log (OPS-5.3): each line keeps its members and gains `timestamp`, equal to `time`, `level` `error`, and `message`, equal to `code`. No line holds what OPS-5.2 forbids.
- **ADM-10.5.** **Secret from a file.** Every key that accepts `secret:<name>` (ADM-2.2) also accepts the table `{ file = "<absolute path>" }`, with that one member. The file holds what OPS-4.1a states for the use, and the file, not its directory, passes the permission check of OPS-4.1. A path that is not absolute is `value not allowed`. `secrets.directory` is required only when a key uses `secret:<name>`. `accipiter check` also reads every secret file and checks its content for its use, with the codes of start-up (OPS-4.1, OPS-4.1a), and names the key, never a content.
- **ADM-10.6.** **Generated keys.** A signing key and an encryption key are also accepted as 64 hexadecimal digits, the 32 bytes an installer generated: for an encryption key they are the key, and for a signing key the Ed25519 private key (the seed of RFC 8032). The comparisons of OPS-4.3a and the `kid` of each key are those of the same key in its other form.
- **ADM-10.7.** **Listening address in two keys.** `doors.api.listen_address` (an IP address) and `doors.api.listen_port` (1 to 65535) together replace `doors.api.listen`. Both or neither are present; `listen` together with either is `value not allowed` on `doors.api.listen`; one without the other is `required` on the missing one. The rules of `listen` apply to the pair. `doors.api.tls.private_key` also accepts an absolute path as a string, with the meaning of `{ file = "<path>" }`.
- **ADM-10.8.** **Places as paths.** `storage.durable.url`, `storage.seals.url` and `storage.work.url` also accept an absolute path of the platform, with the meaning of the `file://` address of that directory (OPS-2.8).
- **ADM-10.9.** **Checking a stopped copy.** `accipiter backup verify --config <file> --source <directory> [--keys <file>]` checks a copy made while Accipiter was stopped. `<directory>` holds `durable/` and `seals/`, each with the content of that place at its root. It runs the checks of AUD-8.3a over every period the copy holds, without the seal copy and the time-stamp services, and also reads every object of both directories whose form Accipiter defines. The trusted public seal keys are that of `audit.seal_signing_key` and, with `--keys`, those of that set (AUD-8.4a); the keys inside the copy are never trusted. It prints and exits as AUD-8.4a states; an object that cannot be read or has another form prints `ACC_AUD_UNAVAILABLE` and exits with status 1. From the configuration it uses only that key. It opens no network connection, takes no lock, does not touch the configured places and writes nothing.
- **ADM-10.10.** **Exit codes.** `accipiter` exits only with the statuses its commands state: 0, success; 1, the command failed or found a problem; 2, usage (ADM-2.13). A command that states another status lists it in the release sheet.
- **ADM-10.11.** **Nothing outside its places.** `accipiter serve` writes only in the places of `[storage]`, `storage.local_temp.path` included, and works with its own directory read-only.

## Test cases

| # | Case | Expected result | Rule |
|---|---|---|---|
| 1 | `accipiter --version` with no configuration | `accipiter <version>`; status 0 | ADM-10.1 |
| 2 | `probe` of a ready replica, in `upstream` and in `direct` mode | Status 0, nothing printed | ADM-10.2 |
| 3 | `probe` of a stopped replica, of one that answers 503, and of a listener that never answers | Status 1, within 5 seconds | ADM-10.2 |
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
