# Secrets and keys

## Purpose

How Accipiter reads secrets and which keys exist.

## Depends on

[`storage.md`](storage.md), [`../engineering/technology.md`](../engineering/technology.md) (TEC-1.7, TEC-3.1), [`../behavior/admin/operations.md`](../behavior/admin/operations.md) (ADM-7.3).

## OPS-4 Secrets and keys

- **OPS-4.1.** A secret `secret:<name>` is read from a file `<name>` in the declared secrets directory, which the deployment system mounts. Accipiter MUST NOT start if that directory or its files are readable by other system users (TEC-1.7 for each platform). On Linux and macOS, "readable by other system users" means that the directory, or any entry in it, has a permission bit for the group or for others (`mode & 0o077` is not zero). Each entry is checked after following symbolic links; a subdirectory is checked on its own mode, and its content is not read. On Windows, it means that the discretionary access control list of the directory, or of an entry, has an access-allowed entry granting read access (`FILE_READ_DATA`, `GENERIC_READ` or `GENERIC_ALL`) to a security identifier other than the owner of the path, `SYSTEM` (`S-1-5-18`) and `Administrators` (`S-1-5-32-544`); a path without such a list is readable by everyone. The failure names the path and never a content (`ACC_OPS_SECRETS_PERMISSIONS`).
- **OPS-4.1a.** **Secret files.** A secret file holds UTF-8 text; exactly one final line break (`\n` or `\r\n`) is removed and nothing else. Its content depends on the use:

  | Use | Content |
  |---|---|
  | Signing key (receipts, session tickets, seals) | An Ed25519 private key in PKCS#8 PEM (`-----BEGIN PRIVATE KEY-----`) |
  | Encryption key (cache, jobs and spools, audit master key) | 32 random bytes in base64url without padding |
  | S3 credentials of a place | Two lines: the access key id, then the secret access key |
  | TLS private key of a door | One private key in PEM (PKCS#8 `-----BEGIN PRIVATE KEY-----`, or the PKCS#1 or SEC1 forms) matching its certificate |
  | Password or client secret (ClickHouse, introspection, DuckDB source) | The value itself, one line |

  From 0.6.0 the two kinds of key also have the hexadecimal form of ADM-10.6. A file that does not match its use is a start-up failure `ACC_OPS_SECRET_INVALID`, naming the secret and never its content.
- **OPS-4.2.** Secrets are read at start-up and when a key is rotated (ADM-7.3). They are never written to disk, logs, traces or memory dumps.
- **OPS-4.3.** Each use has its own key, all different: receipt signing, session ticket signing, seal signing, cache encryption, job and spool encryption, and the audit log master key.
- **OPS-4.3a.** **Checked at start-up.** Accipiter compares the keys it reads at start-up: two signing keys with the same public key, or two encryption keys with the same 32 bytes, prevent start-up with `ACC_OPS_KEY_REUSED`, naming the two configuration keys and never a content. A session-ticket key equal to the receipt key is refused this way.
- **OPS-4.4.** Using a hardware security module or a key management service for the signing keys is outside the MVP. The internal signing interface MUST allow adding one without changing anything else.

## Codes

| Code | Rule | Class |
|---|---|---|
| `ACC_OPS_SECRETS_PERMISSIONS` | OPS-4.1 | Does not start |
| `ACC_OPS_SECRET_INVALID` | OPS-4.1a | Does not start |
| `ACC_OPS_KEY_REUSED` | OPS-4.3a | Does not start |

## Test cases

| # | Case | Expected result | Rule |
|---|---|---|---|
| 1 | Secrets directory readable by others | Accipiter does not start | OPS-4.1 |
| 1a | `sessions.signing_key` and `receipts.signing_key` name two files with the same key | Accipiter does not start, `ACC_OPS_KEY_REUSED` | OPS-4.3a |
