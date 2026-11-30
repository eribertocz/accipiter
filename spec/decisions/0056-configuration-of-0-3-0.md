# 0056 — Configuration, secrets and storage of 0.3.0

**Decided by:** Specification author (technical decision, FLU-11.1). **Date:** 2026-11-30. **Status:** accepted.

## Context

The 0.3.0 rules need keys that no configuration block showed, secret files with no defined
content, and a byte-size grammar; two places were declared twice; and four parts of 0.3.0 had no
crate. Found while preparing the 0.3.0 issues.

## Decisions

| Gap | Decision | Rules |
|---|---|---|
| Keys with no block | `[models] require_second_approver`, `[receipts] signing_key`, `[mergus] catalog_url, credentials, environment`, `[storage.s3] endpoint, region, path_style`, and `workers`, `worker_memory`, `worker_threads`, `worker_temp` in `[limits.defaults]` | ADM-3.4, RCP-4.2, SES-6.1, OPS-2.1, LIM-1.1, EXD-3.1 |
| Required and unavailable keys in 0.3.0 | Listed in ADM-2.9; one lane, so lanes, circuit breaker, cache, jobs, discover, sessions, MCP, SQL, ClickHouse and audit forwarding are `not yet available`; TLS `direct` becomes available | ADM-2.9, RDM-4.3, API-2.2 |
| Content of secret files | A table per use: Ed25519 PKCS#8 PEM, 32-byte base64url keys, two-line S3 credentials, one-line passwords; one final line break removed; `ACC_OPS_SECRET_INVALID` otherwise | OPS-4.1a |
| Byte sizes | Integer and unit `B`, `KB`, `MB`, `GB`, `TB`, powers of 1024 | ADM-2.9 |
| Duplicate places | `[audit.store]` and `[audit.seal_store]` take no key: the audit log is in the durable place, seals in the seals place (the empty tables stay so that existing files keep their reports). `executors.duckdb.temp_root` removed: `storage.local_temp.path` holds the DuckDB temporary directories | OPS-2.1, EXD-3.1 |
| Seals without a cap | `storage.seals.max_bytes` | OPS-2.6 |
| Crates | Model registry and active pointer in `accipiter-semantic`; Mergus catalog reading in `accipiter-session`; the secrets directory and its permission check in `accipiter-storage`; OTLP export in `accipiter-program` | ENG-2 |
| One binary or two | Two binaries in one archive, as the release already ships: `accipiter` and `accipiter-worker`, started from the same directory | OPS-1.1 |
