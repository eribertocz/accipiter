# Technology

## Purpose

The language, the dependencies and the tools of Accipiter, and the rule a dependency must meet.
Versions named here are those current on 2026-11-28; each is pinned exactly when adopted, and the
lock file of the repository is the source of truth.

## Depends on

[`../architecture/secrets-and-keys.md`](../architecture/secrets-and-keys.md), [`testing.md`](testing.md) (TST-3), [`../doors/api/endpoints.md`](../doors/api/endpoints.md) (API-8).

## TEC-1 Language and build

- **TEC-1.1.** Language: Rust, edition 2024. Compiler: the stable release current when 0.1.0 starts (today Rust 1.100), pinned in `rust-toolchain.toml`.
- **TEC-1.2.** Raising the compiler version is a change of its own, in its own pull request, with the whole CI green.
- **TEC-1.3.** No unsafe code: `#![forbid(unsafe_code)]` in every Accipiter crate. Unsafe code of dependencies (DuckDB, cryptography) stays inside them.
- **TEC-1.4.** No `unwrap`, `expect` or `panic!` outside tests, checked by the linter.
- **TEC-1.5.** **Platforms.** The same as Menura: Linux x86-64, macOS x86-64, macOS ARM64 and Windows x86-64. One binary per platform.
- **TEC-1.6.** **Same results.** For the same input, Accipiter gives byte-identical results on every platform: the same values, the same result fingerprint and the same receipt except for its instants and its signature. A test compares the fingerprints of the conformance suite across platforms.
- **TEC-1.7.** **What depends on the platform** is handled inside one component, never spread through the code: checking that the secrets directory and the temporary directory are not readable by other users (permissions on Linux and macOS, access control lists on Windows); starting and stopping worker processes; and the signals of an orderly shutdown.
- **TEC-1.8.** Text files of the repository use LF line endings on every platform, and no repository path uses a name Windows reserves.

## TEC-2 Rule for every dependency

- **TEC-2.1.** A direct dependency is adopted only if it meets **all** of:
  1. it is maintained by the project that owns the technology, by a recognized foundation or by an organization with a dedicated team; or it is so widely used in Rust that abandoning it would affect the whole ecosystem;
  2. it has published releases in the last 12 months and fixes security defects;
  3. its license is on the allowed list (TEC-6.2);
  4. it does not declare itself passively maintained or abandoned;
  5. the maintainer approves it in `deny.toml`.
- **TEC-2.2.** If no dependency meets TEC-2.1, the function is implemented inside Accipiter, with tests against vectors published by the standard or by the reference implementation. **Cryptographic primitives are never implemented:** only formats around them.
- **TEC-2.4.** **Git sources.** Only two kinds of crate are taken by `git` instead of crates.io, each from its public GitHub repository and an exact commit (`rev`, the full hash), never a branch or a tag alone:
  1. a crate of an Ornis project that is not published on crates.io (today `menura-core`); when the project publishes it, Accipiter moves to the published version;
  2. a crate of TEC-3 whose crates.io package cannot build a feature TEC-3 requires (today `duckdb` and its `libduckdb-sys`, whose package has no sources for `icu`, decision 0076): the commit is the one the pinned crates.io release was made from, with its submodules; when a crates.io release builds that feature, Accipiter moves to it.

  `deny.toml` allows exactly those repositories in `allow-git`, and no other.
- **TEC-2.3.** Indirect dependencies are checked with the same tools (TEC-5), and a known vulnerability in any of them blocks CI.

## TEC-3 Direct dependencies

| For | Crate | Version today | Maintained by | Meets TEC-2.1 |
|---|---|---|---|---|
| Async runtime | `tokio` | 1.x | Tokio project | Yes |
| API door | `axum` | 0.8 | Tokio project | Yes |
| TLS | `rustls` with the `aws-lc-rs` provider | 0.23 | rustls organization; AWS | Yes |
| Cryptography (Ed25519, AES-256-GCM, SHA-256, RSA and ECDSA to verify tokens) | `aws-lc-rs` | 1.17 | AWS, dedicated team | Yes |
| gRPC (SQL door) | `tonic` | 0.14 | Hyperium project | Yes, with a note (TEC-3.2) |
| Arrow | `arrow` | 60, the version the pinned `duckdb` uses | Apache Arrow | Yes, with a note (TEC-3.5) |
| SQL door | `arrow-flight` (`flight-sql`) | The version of `arrow` | Apache Arrow | Yes |
| Parquet | `parquet` (without default features; `arrow`, `snap`), from 0.11.0, only to write and read exported files (JOB-5.2a, RCP-7.4) | 60, as `arrow`: the same project and release | Apache Arrow | Yes, with a note (TEC-3.5) |
| DuckDB | `duckdb` (without default features; `bundled`, `icu`, `parquet`), from the `duckdb/duckdb-rs` repository (TEC-2.4, decision 0076); from 0.4.0 also the `ducklake` extension binary that the DuckDB project signs for that DuckDB version, pinned by SHA-256 per platform (EXD-2.4, decision 0096) | The one Menura pins (1.20001.0, DuckDB 2.0.1, for Menura 1.5.0), at the commit of that release | DuckDB project | Yes |
| ClickHouse | `clickhouse` | 0.15 | ClickHouse | Yes |
| Semantic compiler | `menura-core` | 1.8.0 (git tag `v1.8.0`, commit `bf1ac61a6a938d38ea292de037e377f6299d32de`) | Own project; not on crates.io (TEC-2.4) | — |
| In-memory cache | `moka` | 0.12 | moka-rs organization; used by crates.io | Yes, by wide use |
| Observability | `tracing` | 0.1 | Tokio project | Yes |
| HTTP server and client | `hyper`, `hyper-util`, `http` | 1.x, 0.1, 1.x | Hyperium project | Yes |
| TLS for the server and the HTTPS client | `tokio-rustls`, `hyper-rustls`, `rustls-pki-types`, `rustls-native-certs` | 0.26, 0.27, 1.x, 0.8 | rustls organization | Yes |
| Observability | `opentelemetry`, `opentelemetry_sdk`, `opentelemetry-otlp` (without default features; `http-proto`, `trace`, `metrics`, `logs`; its HTTP client is Accipiter's `hyper` client), `opentelemetry-http` (only for its `HttpClient` trait, without default features) | 0.32 | OpenTelemetry (CNCF) | Yes, with a note (TEC-3.4) |
| Serialization and configuration | `serde`, `serde_json`, `toml` | 1.x | Long-standing ecosystem maintainers | Yes, by wide use |
| Unicode normalization of the texts that are searched (DIS-4.2a), from 0.7.0 | `unicode-normalization` | 0.1 | unicode-rs organization; over 700 million downloads | Yes, by wide use |
| Civil days in the business time zone (LIM-4.4a), from 0.9.0 | `jiff` (without default features; `alloc`, `tzdb-bundle-always`: the time zones it carries, never those of the system, so that the four platforms and Menura agree) | 1.x, the version `menura-core` resolves | Its author, one person; over 390 million downloads, and `arrow` moves to it (TEC-3.5) | Yes, by wide use |
| Identifiers | `uuid` (version 7) | 1.x | uuid-rs organization | Yes, by wide use |
| Formats of RFC 3161 time stamps (AUD-7.5) and the basic constraints of the authorities of `tls_trust_bundle` (IDN-2.4a), reading and writing DER only; no cryptography | `der`, `x509-cert`, `cms` | 0.7, 0.2, 0.2 | RustCrypto organization | Yes |
| Windows system calls (the access control list of OPS-4.1 only, Windows targets only) | `windows-sys` | 0.61 | Microsoft | Yes |
| Property tests (ENG-5.6), in tests only | `proptest` | 1.x | proptest-rs organization | Yes, by wide use |

- **TEC-3.1.** All cryptography goes through `aws-lc-rs`, TLS included. Two cryptographic libraries are never mixed.
- **TEC-3.2.** **`tonic`.** Its project accepts no new features in its core while it prepares an official gRPC implementation for Rust, and keeps fixing security defects. Accipiter uses it because `arrow-flight` depends on it, and follows `arrow-flight` when that changes.
- **TEC-3.3.** **MCP without a library.** The official Rust SDK, `rmcp`, is not used. What this door needs of the protocol is three methods without state (MCP-2.2a), and the SDK brings its own HTTP server, sessions, older versions of the protocol and generated schemas, beside the ones that Accipiter already has or must not have. The messages are written with `serde_json` inside `accipiter-door-mcp`, and the official suite proves them (TST-3.3). It is evaluated again if the door offers tasks or subscriptions (MCP-7.4). **[Verified: `rmcp` 3.17.0, 2026-12-26]**
- **TEC-3.4.** **OpenTelemetry.** Its Rust crates are still 0.x and may break compatibility between minor versions. Traces are beta; metrics and logs are stable. Accipiter isolates their use in one component.
- **TEC-3.5.** **`chrono`.** RustSec declared it unmaintained (RUSTSEC-2026-0543); its successor is `jiff`. `arrow` 60 still requires it and is moving to `jiff` (apache/arrow-rs#9183). Accipiter's own code MUST NOT use `chrono`; it is accepted only as a dependency of `arrow` and `duckdb`, with the advisory ignored in `deny.toml` for that reason, until a release of `arrow` without it, which Accipiter then adopts and the ignore is removed.

## TEC-4 What is implemented inside (TEC-2.2)

| What | Why there is no dependency | Tested against |
|---|---|---|
| Access token validation and JWS signing | The most used Rust crate declares itself passively maintained (decision 0026) | Examples of RFC 7515 and RFC 8037; the attack catalog |
| Canonical JSON (RFC 8785) | The crates that exist are each maintained by one person, which fails TEC-2.1 (decision 0036) [Verified: crates.io and GitHub, 2026-11-28] | Examples of RFC 8785 |
| LtHash32 (result fingerprint) | No official Rust crate | Test vectors of the reference implementation (Folly) |
| Typo-tolerant search (discover) | An edit distance over short texts | Own cases |
| S3 client (object storage, OPS-2) | `object_store` brings two unmaintained crates, `chrono` and `humantime` (decision 0063) | The Signature Version 4 examples of the AWS documentation; a real S3-compatible server (TST-3.6) |

- **TEC-4.1.** **Token validation.** A thin layer splits the three parts of the token, decodes them and verifies the signature with `aws-lc-rs`. The checks of IDN-3 are written one by one, and the attack catalog tests them. The same layer signs session tickets and receipts.
- **TEC-4.2.** The element hash of LtHash32 is SHA-384 and AES-256 in counter mode, both from `aws-lc-rs`, as RCP-3.3b states. BLAKE2xb, the expansion of the reference implementation, is not offered by `aws-lc-rs`, and TEC-2.2 forbids implementing it, so `acc-fp2` does not reproduce the vectors of the reference implementation and publishes its own.
- **TEC-4.3.** **S3 client.** Only the operations OPS-2 needs: put, conditional put (`If-None-Match: *` and `If-Match`), get, head and list. Requests go through `hyper` and `hyper-rustls`, as the client of the identity issuers does; Signature Version 4 is a format around HMAC-SHA-256 and SHA-256 of `aws-lc-rs`. The work place and the local temporary disk are plain files.

## TEC-5 Tools

| Tool | For | Maintained by |
|---|---|---|
| `rustfmt` | Code format | Rust project |
| `clippy` | Static analysis, warnings as errors | Rust project |
| `cargo-deny` | Licenses, sources, duplicate versions and security advisories | Embark Studios |
| `just` | Repository tasks | Community; also used by Menura |
| `cargo-fuzz` | Garbage requests (TST-2.13); needs a pinned nightly compiler and runs on Linux x86-64 only (TEC-5.3) [Verified: github.com/rust-fuzz/cargo-fuzz, 2026-11-28] | rust-fuzz organization |
| `cargo-cyclonedx` | Bill of materials of each release, CycloneDX 1.5 in JSON [Verified: github.com/CycloneDX/cyclonedx-rust-cargo, 2026-11-28] | CycloneDX (OWASP Foundation) |
| `cargo-llvm-cov` | Line coverage per crate, for the floors of CIN-1.11 | Taiki Endo (taiki-e) |
| `cargo-mutants` | Mutation testing of the core crates (CIN-2.6), from 0.10.0 | Martin Pool (sourcefrog) |
| GitHub artifact attestations | Signature and provenance of each release (SLSA level 2, Sigstore) | GitHub |
| Keycloak and a second provider | Identity in tests (TST-3.2) | Keycloak (CNCF) |
| An MCP client of a tier 1 official SDK, and the MCP conformance suite | Tests of the MCP door | MCP project |
| ADBC Flight SQL driver, from Python | Tests of the SQL door | Apache Arrow |
| An S3-compatible object store: Versity S3 Gateway, pinned by image digest in CI | Storage tests (TST-3.6) | Versity Software |

- **TEC-5.1.** Tools are pinned by version too, in the repository or in CI.
- **TEC-5.2.** **API description.** The OpenAPI 3.1 file is written by hand as a contract, and a test checks that every route of the code is in it and the reverse (API-8, decision 0027).
- **TEC-5.3.** **Nightly compiler.** Only the `fuzz` job of CI uses a nightly compiler, pinned to an exact date, on Linux x86-64. Building, testing and releasing MUST use the stable compiler of TEC-1.1 (decision 0037).
- **TEC-5.4.** **Check scripts.** The checks under `scripts/ci/` and the specification programs are Python 3 with its standard library. They MAY use only `jsonschema` and `PyYAML` besides it, pinned to exact versions where CI installs them. They are never part of a release (decision 0041).

## TEC-6 Licenses

- **TEC-6.1.** License of Accipiter: Apache-2.0, the same as Menura.
- **TEC-6.2.** Licenses allowed in dependencies: MIT, Apache-2.0, BSD-2-Clause, BSD-3-Clause, ISC, Zlib, Unicode-3.0 and those of OpenSSL or ISC used by `aws-lc-rs` **[Default]**. `CC0-1.0` is allowed only for `tiny-keccak`, which `arrow` 60 brings through `ahash` and the build-time macro `const-random-macro`, until `arrow` no longer brings it (decision 0078). `NCSA` is allowed only for `libfuzzer-sys`, which every target of `cargo-fuzz` links (TST-2.13): it is used only in `fuzz/` and is never shipped (approved by the maintainer on 2026-12-28). None that obliges the user's code to be released (copyleft).
- **TEC-6.3.** The list is kept in `deny.toml`, and widening it needs the maintainer's approval.

## TEC-7 What is not used

| Not used | Reason |
|---|---|
| JDBC, ODBC, PostgreSQL or MySQL wire protocols | Row-based |
| Python, Java or Go inside Accipiter | One language |
| Additional servers (Redis, PostgreSQL, queues) | OPS-2, OPS-3: object storage only |
| Artificial intelligence | It belongs to Nucifraga |
| A second cryptographic library | TEC-3.1 |
| Third-party services outside the company | OPS-2.7 |

## OPS-6 Dependencies

- **OPS-6.1.** A dependency is adopted only under TEC-2.1 and with the maintainer's approval in `deny.toml`.
- **OPS-6.2.** Every direct dependency is listed in TEC-3 with its reason and its maintainer. Adding one requires changing that table.
- **OPS-6.3.** Versions are pinned exactly. DuckDB and the ClickHouse dialect follow the versions Menura pins (EXD-2.1, EXC-2.1).
- **OPS-6.4.** No unsafe code in Accipiter, and no `unwrap`, `expect` or `panic!` outside tests. The code rules are those of Menura and Mergus.
- **OPS-6.5.** Every release is signed, carries its bill of materials, and its dependencies are checked against security advisories on every change and every day.

## Repository files that pin the technology

| File | Content |
|---|---|
| `rust-toolchain.toml` | Exact Rust version and components (`rustfmt`, `clippy`) |
| `Cargo.toml` (root) | Workspace dependency versions, edition 2024, `unsafe_code = "forbid"` and `clippy` lints |
| `Cargo.lock` | Exact versions, committed |
| `deny.toml` | Allowed licenses, sources and dependencies, approved by the maintainer |
| `justfile` | Tasks: format, lint, tests, conformance, specification checks |

## Test cases

| # | Case | Expected result | Rule |
|---|---|---|---|
| 1 | A crate with `unsafe` | Does not compile | TEC-1.3 |
| 2 | An `unwrap` outside tests | CI fails | TEC-1.4 |
| 3 | A dependency not approved in `deny.toml` | CI fails | TEC-2.1 |
| 4 | A dependency with a license that is not allowed | CI fails | TEC-6.2 |
| 5 | A known vulnerability in an indirect dependency | CI fails | TEC-2.3 |
| 6 | Two cryptographic libraries in the dependency tree | CI fails | TEC-3.1 |
| 7 | Examples of RFC 7515, 8037 and 8785 | Pass | TEC-4 |
| 8 | The conformance suite on the four platforms | Same fingerprints | TEC-1.6 |
| 9 | Secrets directory readable by another user, on Linux, macOS and Windows | Accipiter does not start | TEC-1.7 |
| 10 | A dependency missing from `deny.toml` | CI fails | OPS-6.1 |
