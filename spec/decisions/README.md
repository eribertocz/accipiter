# Decisions

## Purpose

Why Accipiter is the way it is: one numbered file per architectural decision, with its context,
the options considered, the decision, its consequences and the rules it affects (ENG-6.1).
Implementers do not read this folder: the rules already contain the decisions. It serves the
maintainer and the specification author. A decision is never edited after it is accepted: a
new decision supersedes it.

## Depends on

[`../engineering/standards.md`](../engineering/standards.md) (ENG-6), [`../engineering/development-workflow.md`](../engineering/development-workflow.md) (FLU-11.1).

## Index

| # | Decision | Decided by, date | Rules |
|---|---|---|---|
| 0001 | [Three doors, columnar protocols only](0001-three-columnar-doors.md) | Maintainer, 2026-11-26 | PRI, RDM-6 |
| 0002 | [OAuth 2.1 and OpenID Connect only](0002-oauth-only-identity.md) | Maintainer, 2026-11-26 | IDN |
| 0003 | [Receipt in three levels](0003-receipt-in-three-levels.md) | Maintainer, 2026-11-26 | RCP-1.4, REC-6.5 |
| 0004 | [Business time zone by default, never guessed](0004-business-time-zone.md) | Maintainer, 2026-11-26 | SES-3.3 |
| 0005 | [The MVP is the complete Accipiter](0005-mvp-is-complete.md) | Maintainer, 2026-11-27 | RDM-2 |
| 0006 | [DuckDB in separate worker processes](0006-duckdb-worker-processes.md) | Maintainer, 2026-11-28 | EXD-1, LIM-2.5 |
| 0007 | [ClickHouse on an untested version](0007-clickhouse-untested-version.md) | Maintainer, 2026-11-28 | EXC-2 |
| 0008 | [Never a truncated result](0008-never-a-truncated-result.md) | Maintainer, 2026-11-28 | REC-1.4, MCP-4.4 |
| 0009 | [Object storage as the only store](0009-object-storage-only.md) | Maintainer, 2026-11-28 | OPS-2, OPS-3 |
| 0010 | [Session without server state](0010-stateless-session-ticket.md) | Specification author, approved by the maintainer, 2026-11-28 | SES-1.6, SES-7.2 |
| 0011 | [JWS with Ed25519 for tickets, receipts and seals](0011-jws-ed25519-signatures.md) | Specification author, approved by the maintainer, 2026-11-28 | SES-2.1, RCP-4.1, AUD-7.2 |
| 0012 | [Result fingerprint with LtHash32](0012-lthash32-fingerprint.md) | Specification author, approved by the maintainer, 2026-11-28 | RCP-3 |
| 0013 | [Pinned read when attaching the catalog](0013-pin-when-attaching.md) | Specification author, approved by the maintainer; Mergus decision 0055, 2026-11-28 | EXD-4.4, EXD-4.5 |
| 0014 | [Cache partitioned by dialect and engine version](0014-cache-partition-by-engine.md) | Menura specification author, 2026-11-28 | CCH-1.3a |
| 0015 | [Live tables are never cached](0015-live-tables-never-cached.md) | Specification author, approved by the maintainer, 2026-11-28 | CCH-2.2 |
| 0016 | [Moving to background restarts; lanes do not borrow](0016-background-restarts-no-borrowing.md) | Specification author, approved by the maintainer, 2026-11-28 | JOB-4.3, LIM-2.5 |
| 0017 | [Permissions are checked again when a job is collected](0017-recheck-permissions-on-collect.md) | Specification author, approved by the maintainer, 2026-11-28 | JOB-3.2 |
| 0018 | [Rehearsal and repeat return no values](0018-rehearsal-and-repeat-return-no-values.md) | Specification author, approved by the maintainer, 2026-11-28 | ADM-4.4, ADM-5.6 |
| 0019 | [Models are registered as immutable copies](0019-registered-immutable-models.md) | Specification author, approved by the maintainer, 2026-11-28 | ADM-3.1 |
| 0020 | [Personal-data mark derived from Mergus and Menura](0020-derived-personal-data-mark.md) | Specification author, approved by the maintainer; reviewed by the Menura specification author, 2026-11-28 | AUD-4.5 to AUD-4.10 |
| 0021 | [DPoP in the API door only](0021-dpop-in-api-only.md) | Specification author, approved by the maintainer, 2026-11-28 | IDN-10 |
| 0022 | [No Flight SQL protocol sessions](0022-no-flight-sql-sessions.md) | Specification author, approved by the maintainer, 2026-11-28 | SQL-2.5, SQL-2.6 |
| 0023 | [MCP: tools only, fixed list](0023-mcp-fixed-tools.md) | Specification author, approved by the maintainer, 2026-11-28 | MCP-3.1, MCP-7.4 |
| 0024 | [Iceberg, Delta and loose Parquet after 1.0.0](0024-other-table-formats-after-mvp.md) | Specification author, approved by the maintainer, 2026-11-28 | EXD-4.12, RDM-6 |
| 0025 | [Four platforms, as Menura](0025-four-platforms.md) | Maintainer, 2026-11-28 | TEC-1.5 |
| 0026 | [One cryptographic library; own token validation and JWS signing](0026-single-crypto-library.md) | Maintainer, 2026-11-28 | TEC-3.1, TEC-4.1 |
| 0027 | [API description written first, as a contract](0027-openapi-contract-first.md) | Maintainer, 2026-11-28 | TEC-5.2, API-8 |
| 0028 | [A `ports` crate and a separate worker binary](0028-ports-crate-and-worker-binary.md) | Specification author, by delegation, 2026-11-28 | ENG-2 |
| 0029 | [File and function size enforced by CI](0029-size-limits-enforced.md) | Maintainer, 2026-11-28 | ENG-3.5 |
| 0030 | [Specification structure: one file per unit of work](0030-one-file-per-unit-of-work.md) | Maintainer, 2026-11-28 | CNV |
| 0031 | [Who decides, and consultations with a recommendation](0031-technical-decisions-and-consultations.md) | Maintainer, 2026-11-28 | FLU-11 |
| 0032 | [One point of contact](0032-single-point-of-contact.md) | Maintainer, 2026-11-28 | FLU-1.0, FLU-7.3 |
| 0033 | [Automatic follow-up by the specification author](0033-automatic-follow-up.md) | Maintainer, 2026-11-28 | FLU-12 |
| 0034 | [Economy of implementation sessions](0034-economy-of-implementation-sessions.md) | Maintainer, 2026-11-28 | FLU-13 |
| 0035 | [What 0.2.0 and 0.3.0 need to stand on their own](0035-versions-stand-on-their-own.md) | Specification author (technical decision, FLU-11.1), 2026-11-28 | RDM-2, RDM-3.2 |
| 0036 | [Canonical JSON (RFC 8785) implemented inside Accipiter](0036-canonical-json-implemented-inside.md) | Specification author (technical decision, FLU-11.1), 2026-11-28 | TEC-4 |
| 0037 | [Tools for garbage requests and the bill of materials](0037-fuzzing-and-bill-of-materials-tools.md) | Specification author (technical decision, FLU-11.1), 2026-11-28 | TEC-5, CIN-3, CIN-4 |
| 0038 | [The error-registry check enters 0.1.0](0038-error-registry-check-in-0-1-0.md) | Specification author (technical decision, FLU-11.1), 2026-11-28 | ERR-1.2, RDM-3.2 |
| 0039 | [The scope check reads the files of the linked issue](0039-scope-check-reads-issue-files.md) | Specification author (technical decision, FLU-11.1), 2026-11-28 | CIN-3.5, CIN-3.6 |
| 0040 | [What the configuration of 0.1.0 checks and reports](0040-configuration-in-0-1-0.md) | Specification author (technical decision, FLU-11.1), 2026-11-28 | ADM-2.4, ADM-2.4a, ADM-2.8 to ADM-2.12, RDM-4.1 |
| 0041 | [Conformance cases in TOML; YAML only in CI scripts](0041-cases-in-toml.md) | Specification author (technical decision, FLU-11.1), 2026-11-28 | CFS-1.1, CFS-2, CFS-3, TEC-5.4 |
| 0042 | [Coverage of the version in progress is pending until release](0042-coverage-pending-until-release.md) | Specification author (technical decision, FLU-11.1), 2026-11-28 | CFS-4.5, CFS-3.2, CFS-4.2 |
| 0043 | [Contract values may name an engine](0043-contract-values-may-name-an-engine.md) | Specification author (technical decision, FLU-11.1), 2026-11-28 | ENG-1.5 |
| 0044 | [Gaps closed before the 0.2.0 issues](0044-gaps-closed-before-0-2-0.md) | Specification author (technical decision, FLU-11.1), 2026-11-29 | ENG-1.6, TEC-3, IDN, API, ERR |
| 0045 | [Identity cases left open by token validation](0045-identity-cases-left-open.md) | Specification author (technical decision, FLU-11.1), 2026-11-29 | ERR-1.10, IDN-2.7, IDN-3, IDN-6.3, IDN-8.3, ADM-2.12 |
| 0046 | [API transport cases left open](0046-api-transport-open-cases.md) | Specification author (technical decision, FLU-11.1), 2026-11-29 | API-2, API-2.11, IDN-1.5, IDN-11.3, IDN-11.7 |
| 0047 | [Introspection moves to 0.3.0](0047-introspection-in-0-3-0.md) | Specification author (technical sequencing, FLU-11.1), 2026-11-29 | IDN-9, RDM |
| 0048 | [API door edge cases of 0.2.0](0048-api-door-edge-cases.md) | Specification author (technical decision, FLU-11.1), 2026-11-29 | API-1.3, API-2.8, API-2.9, IDN-1.5, IDN-11.2, IDN-11.9 |
| 0049 | [`accipiter serve` in 0.2.0](0049-serve-in-0-2-0.md) | Specification author (technical sequencing, FLU-11.1), 2026-11-29 | API-2.2, ADM-2.12 |
| 0050 | [The two real identity providers of the tests](0050-identity-providers-for-tests.md) | Specification author (technical decision, FLU-11.1), 2026-11-30 | TST-3.2 |
| 0051 | [Cases of serve, development mode and the simulator](0051-serve-dev-simulator-cases.md) | Specification author (technical decision, FLU-11.1), 2026-11-30 | ADM-2.9, API-2.2, IDN-12, IDN-13.4 |
| 0052 | [Recognizing a machine token of Keycloak](0052-machine-token-marker.md) | Specification author (technical decision, FLU-11.1), 2026-11-30 | IDN-8.3 |
| 0053 | [Start-up lines of serve and details of the simulator](0053-serve-start-up-and-simulator-details.md) | Specification author (technical decision, FLU-11.1), 2026-11-30 | API-2.2, IDN-12.8, IDN-13.4 |
| 0054 | [`menura-core` from its repository, pinned by commit](0054-menura-from-git.md) | Maintainer, on the recommendation of the specification author, 2026-11-30 | TEC-2.4, TEC-3 |
| 0055 | [Requests, error messages and result types of 0.3.0](0055-requests-errors-and-result-types-of-0-3-0.md) | Specification author (technical decision, FLU-11.1), 2026-11-30 | ERR-1.3, ERR-1.10, ERR-2.4, REC-2.3 |
| 0056 | [Configuration, secrets and storage of 0.3.0](0056-configuration-of-0-3-0.md) | Specification author (technical decision, FLU-11.1), 2026-11-30 | ADM-2.9, OPS-1.1, OPS-4.1a, ENG-2 |
| 0057 | [Fingerprint, receipt and audit records of 0.3.0](0057-receipt-fingerprint-and-audit-of-0-3-0.md) | Specification author (technical decision, FLU-11.1), 2026-12-01 | RCP-2.10, RCP-3.3b, RCP-4.3, AUD-3.5, TEC-4.2 |
| 0058 | [Sources, adoption and upstream pins of 0.3.0](0058-sources-adoption-and-upstream-pins-of-0-3-0.md) | Specification author (technical decision, FLU-11.1), 2026-11-30 | EXD-2.5, EXD-4.9, EXD-4.11, EXD-8.1, SES-6.2, ADM-2.8, ADM-3.4, TST-3.5, RCP-2.6, RDM-5 |
| 0059 | [Administration and API details of 0.3.0](0059-admin-and-api-of-0-3-0.md) | Specification author (technical decision, FLU-11.1), 2026-12-01 | ADM-1.4, ADM-2.4a, ADM-2.8, ADM-3.1, ADM-3.3, ADM-3.4, ENG-1.6, OPS-2.3, API-3.2, API-3.3, API-3.4, API-4.2, API-6.1, API-6.2, API-8.1 |
| 0060 | [Limits, introspection and observability of 0.3.0](0060-limits-introspection-and-observability-of-0-3-0.md) | Specification author (technical decision, FLU-11.1), 2026-12-01 | LIM-4, LIM-6.2, IDN-9.5, OPS-5, OPS-1.6, API-9.2, RCP-2.7 |
| 0061 | [Permissions of the secret directory on Linux and macOS](0061-secret-directory-permissions-on-linux-and-macos.md) | Specification author (technical decision, FLU-11.1), 2026-12-01 | OPS-4.1 |
| 0062 | [`object_store` 0.14](0062-object-store-0-14.md) | Specification author (technical decision, FLU-11.1), 2026-12-02 | TEC-2, TEC-3.1 |
| 0063 | [Accipiter's own S3 client](0063-own-s3-client.md) | Specification author (technical decision, FLU-11.1), 2026-12-02 | TEC-2, TEC-4.3, OPS-2, OPS-2.3 |
| 0064 | [The Windows check of the secret directory](0064-windows-access-control-list-check.md) | Maintainer, 2026-12-02 | ENG-3.1, TEC-2, OPS-4.1 |
| 0065 | [The S3 client may use the outbound HTTPS libraries](0065-storage-outbound-https.md) | Specification author (technical decision, FLU-11.1), 2026-12-02 | ENG-1.6 |
| 0066 | [The place of `accipiter-windows-acl` in ENG-2](0066-windows-acl-crate-in-the-graph.md) | Specification author (technical decision, FLU-11.1), 2026-12-02 | ENG-2, ENG-2.4 |
| 0067 | [OTLP over HTTP](0067-otlp-over-http.md) | Specification author (technical decision, FLU-11.1), 2026-12-02 | OPS-5.1, TEC-2, ENG-1.6 |
| 0068 | [`opentelemetry-http` for the OTLP client](0068-opentelemetry-http.md) | Specification author (technical decision, FLU-11.1), 2026-12-02 | TEC-2 |
| 0069 | [The open bytes of `acc-fp1`](0069-fingerprint-bytes.md) | Specification author (technical decision, FLU-11.1), 2026-12-03 | RCP-3.3, RCP-3.3b |
| 0070 | [Where the audit records of 0.3.0 are stored](0070-audit-object-layout.md) | Specification author (technical decision, FLU-11.1), 2026-12-03 | AUD-3.5 |
| 0071 | [Details of the 0.3.0 audit records](0071-audit-record-details.md) | Specification author (technical decision, FLU-11.1), 2026-12-03 | AUD-1.2, AUD-2.2, AUD-3.4, AUD-3.5 |
| 0072 | [The introspection exception of IDN-1.8](0072-introspection-exception-of-idn-1-8.md) | Specification author (technical decision, FLU-11.1), 2026-12-05 | IDN-1.8, IDN-9.5 |
| 0073 | [Where the history of receipt keys is kept](0073-receipt-key-history.md) | Specification author (technical decision, FLU-11.1), 2026-12-05 | RCP-4.3 |
| 0074 | [The DuckDB build of 0.3.0 and `chrono`](0074-duckdb-build-and-chrono.md) | Maintainer, 2026-12-05 | TEC-2, TEC-3.5, EXD-2.4 |
| 0075 | [No `httpfs` in the 0.3.0 DuckDB build](0075-no-httpfs-in-0-3-0.md) | Specification author (technical decision, FLU-11.1), 2026-12-05 | TEC-2, EXD-2.4 |
| 0076 | [`duckdb` from its repository, so that `icu` is built](0076-duckdb-icu-from-git.md) | Specification author (technical decision, FLU-11.1), 2026-12-05 | TEC-2.4, TEC-3, EXD-2.4 |
| 0077 | [Integer limits are at least 1](0077-limit-integers.md) | Specification author (technical decision, FLU-11.1), 2026-12-05 | ADM-2.9, LIM-1.1, LIM-4.2, LIM-4.3 |
| 0078 | [`CC0-1.0` for `tiny-keccak` only](0078-tiny-keccak-license.md) | Specification author (technical decision, FLU-11.1), 2026-12-06 | TEC-6.2, TEC-6.3 |
| 0079 | [Under which name a DuckDB source is attached](0079-duckdb-attach-names.md) | Specification author (technical decision, FLU-11.1), 2026-12-06 | EXD-3.6, EXD-4.1, EXD-4.9, EXD-4.11 |
| 0080 | [Messages of two DuckDB executor codes](0080-exd-messages.md) | Specification author (technical decision, FLU-11.1), 2026-12-06 | ERR-1.10, EXD-4.7, EXD-4.10 |
| 0081 | [Tables a DuckDB request scans without reading columns](0081-duckdb-attach-unread-tables.md) | Specification author (technical decision, FLU-11.1), 2026-12-06 | EXD-4.1 |
| 0082 | [Details of the model registry](0082-model-registry-details.md) | Specification author (technical decision, FLU-11.1), 2026-12-06 | ADM-3.1, ADM-3.2, ADM-3.3, ADM-3.4, ADM-3.5 |
| 0083 | [Menura runtime codes and the record of a rejected request](0083-runtime-codes-and-admin-rejections.md) | Specification author (technical decision, FLU-11.1), 2026-12-06 | ERR-1.3, AUD-2.2 |
| 0084 | [Which response time the clock check of start-up reads](0084-clock-check-date-header.md) | Specification author (technical decision, FLU-11.1), 2026-12-06 | OPS-1.4 |
| 0085 | [Administration records and the codes of `check --connect`](0085-admin-record-phases.md) | Specification author (technical decision, FLU-11.1), 2026-12-06 | ADM-1.2, ADM-2.4a, AUD-3.5 |
| 0086 | [Operations rules in the coverage of 0.3.0](0086-coverage-of-0-3-0-operations.md) | Specification author (technical decision, FLU-11.1), 2026-12-06 | OPS-2.5, OPS-3.1, OPS-3.2, OPS-3.3, OPS-3.4, OPS-4.4, RDM-3.2 |
| 0087 | [Filters, stage times and checks in the records of 0.3.0, and least permission](0087-audit-record-profile-of-0-3-0.md) | Specification author (technical decision, FLU-11.1), 2026-12-06 | AUD-3.1, AUD-3.5, OPS-2.2 |
| 0088 | [Metric `kind` in the catalog, and a filter on the values of a field](0088-catalog-kind-and-values-filter.md) | Specification author (technical decision, FLU-11.1), 2026-12-07 | DIS-1.5, DIS-5.3 |
| 0089 | [Which Accipiter version adopts each Menura release](0089-menura-adoption.md) | Maintainer, 2026-12-07 | RDM-5.3 |
| 0090 | [Menura versions cited by Accipiter follow Menura's current roadmap](0090-menura-roadmap-versions.md) | Specification author (technical decision, FLU-11.1), 2026-12-07 | DIS-2.7, DIS-10.1, RCP-2.6 |
| 0091 | [Session tickets: format, keys, causes, routes and their records](0091-session-tickets-and-routes.md) | Specification author (technical decision, FLU-11.1), 2026-12-08 | SES-2.4 to SES-2.10, SES-3.3, SES-3.5, SES-3.6, SES-3.10, SES-3.11, SES-5.2, SES-5.4, SES-5.6, SES-5.7, AUD-2.5, OPS-4.3a, API-2.3a, ERR-1.10 |
| 0092 | [The shared adoption list, what a gone pin answers, the retry of SES-7.5 and the closed-session objects](0092-session-adoption-and-pinning.md) | Specification author (technical decision, FLU-11.1), 2026-12-08 | SES-4.1, SES-4.2, SES-6.4, SES-6.6, SES-7.2, SES-7.4, SES-7.5, EXD-4.7, REC-11.2, AUD-3.5, OPS-2.2, OPS-2.5 |
| 0093 | [Live tables in the session and the receipt, versioned data in the receipt, and the gates of 0.4.0](0093-session-receipt-and-gates.md) | Specification author (technical decision, FLU-11.1), 2026-12-08 | RCP-2.3, RCP-2.5, RCP-2.8, SES-5.1, SES-8.1, ADM-8.3, RDM-3.1, TST-2.8, TST-2.14, TST-3.5 |
| 0094 | [Edges of the ticket checks, the key history and the closed-session list](0094-session-ticket-edges.md) | Specification author (technical decision, FLU-11.1), 2026-12-08 | SES-2.4, SES-2.9, SES-7.2, SES-7.3 |
| 0095 | [DuckLake compiled into the binary from a pinned fork of the DuckDB crate](0095-ducklake-static.md) | Maintainer, on the recommendation of the specification author, 2026-12-09 | EXD-2.4, TEC-2.4, TEC-3 |
| 0096 | [DuckLake from the signed extension of the DuckDB project, not from a fork](0096-ducklake-official-extension.md) | Maintainer, on the recommendation of the specification author, 2026-12-10 | EXD-2.4, TEC-2.4, TEC-3 |
| 0097 | [A corrupt entry of the adoption list](0097-corrupt-adoption-entry.md) | Specification author (technical decision, FLU-11.1), 2026-12-10 | SES-6.6 |
| 0098 | [A private extension directory per process](0098-extension-directory.md) | Specification author (technical decision, FLU-11.1), 2026-12-10 | EXD-2.4, EXD-3.5a |
| 0099 | [Describe, news and opening in the past when a store is gone or unreachable](0099-session-describe-gaps.md) | Specification author (technical decision, FLU-11.1), 2026-12-10 | SES-2.2, SES-4.2, SES-5.1, SES-5.2 |
| 0100 | [Attaching a DuckLake catalog pinned to the publication](0100-ducklake-pinned-attach.md) | Specification author (technical decision, FLU-11.1), 2026-12-12 | EXD-2.4, EXD-4.5 |
| 0101 | [A query with a ticket: conflict order, `reference_time` comparison, `data_as_of` and the retention term](0101-ticket-query-gaps.md) | Specification author (technical decision, FLU-11.1), 2026-12-13 | REC-5.1, RCP-2.5a, RCP-2.8, SES-7.5 |
| 0102 | [Release policy](0102-release-policy.md) | Maintainer (scope and release, FLU-11.3), 2026-12-13 | RDM-5, RDM-8, CIN-4.2 |
| 0103 | [Reading DuckLake catalogs of the Mergus shared profile (SQLite) in 0.4.0](0103-ducklake-sqlite-catalog.md) | Maintainer (scope, FLU-11.3), 2026-12-13 | EXD-2.4, EXD-3.5a |
| 0104 | [The consistency suite of 0.4.0](0104-consistency-suite.md) | Specification author (technical decision, FLU-11.1), 2026-12-13 | TST-2.8, TST-2.8a |
| 0105 | [0.4.0 reads the manifest contract of Mergus v0.7.0](0105-mergus-0.7.0-manifest.md) | Specification author (technical decision, FLU-11.1), 2026-12-13 | ADM-2.8, TST-3.5, RDM-5 |
| 0106 | [Installation guide in 0.4.0, container image in 0.5.0](0106-installation-guide-and-image.md) | Maintainer (scope, FLU-11.3), 2026-12-13 | CIN-4.6, CIN-4.7 |
| 0107 | [Audit and memory-budget keys become required with their rules](0107-required-keys-follow-their-rules.md) | Specification author (technical decision, FLU-11.1), 2026-12-13 | ADM-2.9 |
| 0108 | [Direct TLS of the API door](0108-direct-tls.md) | Specification author (technical decision, FLU-11.1), 2026-12-14 | ADM-2.9, API-2.2, OPS-4.1a |
| 0109 | [An engineering review before 1.0.0](0109-engineering-review-before-1.0.md) | Maintainer (scope, FLU-11.3), 2026-12-14 | RDM-3, RDM-3.3 |
| 0110 | [Ontology questions: direction, owners and start conditions](0110-ontology-direction.md) | Maintainer (scope, FLU-11.3), 2026-12-17 | RDM-7 |
| 0111 | [Storage places on a local directory](0111-local-directory-storage.md) | Maintainer (scope, FLU-11.3), 2026-12-19 | OPS-2, RDM-2 |
| 0112 | [Group commit of audit records](0112-audit-group-commit.md) | Specification author (technical decision, FLU-11.1), 2026-12-19 | AUD-6.3, AUD-6.5, AUD-6.6 |
| 0113 | [The original message of the engine is written nowhere](0113-engine-messages-written-nowhere.md) | Specification author (technical decision, FLU-11.1), 2026-12-19 | ERR-1.6, EXD-6.6 |
| 0114 | [Identifiers of test-case rows, their check, and when the case runner arrives](0114-rows-of-test-cases.md) | Specification author (technical decision, FLU-11.1), 2026-12-19 | CFS-1.2, CFS-1.5, CFS-4.6, CFS-4.7, CFS-4.8 |
| 0115 | [Discover before the cache: 0.7.0 and 0.8.0 swap](0115-discover-before-cache.md) | Maintainer (scope, FLU-11.2), 2026-12-20 | RDM-2 |
| 0116 | [The specification findings of 0.6.0](0116-audit-findings-of-0-6-0.md) | Specification author (technical decision, FLU-11.1), 2026-12-20 | OPS-2.14, ADM-3.1a, CIN-1.11, CIN-1.12, CNV-2.4, CNV-2.5 |
| 0117 | [`asked.filters` from the filter terms of Menura 1.6.0](0117-asked-filters-from-filter-terms.md) | Specification author (technical decision, FLU-11.1), 2026-12-20 | AUD-4.11, AUD-4.12 |
| 0118 | [A push to `main` runs every check at once; small receipt details](0118-main-runs-every-check-at-once.md) | Maintainer and specification author, 2026-12-21 | CIN-1.13, CIN-1.8, CIN-5.1, RCP-5.2a, RCP-6.3a, RCP-6.6 |
| 0119 | [How verification reports seal copies and time stamps](0119-seal-copy-and-time-stamp-reports.md) | Specification author (technical decision, FLU-11.1), 2026-12-21 | AUD-7.8, AUD-8.3a, AUD-8.4a, OPS-2.12 |
| 0120 | [Accipiter 0.6.0 is delivered under the contract C6 1.0](0120-delivery-under-c6.md) | Maintainer and specification author, 2026-12-22 | ADM-10, CIN-4.2, CIN-4.3, CIN-4.5, CIN-4.7, CIN-4.8, CIN-4.9, CIN-4.10, RDM-2, RDM-5 |
| 0121 | [A version that reviews the whole product before 1.0.0](0121-total-review-before-1-0-0.md) | Maintainer, 2026-12-22 | RDM-2, RDM-3.4 |
| 0122 | [Accipiter serves the Apache Ossie REST API, after 1.0.0](0122-ossie-rest-api.md) | Maintainer, 2026-12-22 | RDM-7 |
| 0123 | [0.6.0 reads the manifest contract of Mergus v0.8.0](0123-mergus-0-8-0-manifest.md) | Maintainer, 2026-12-22 | ADM-2.8, TST-3.5, RDM-5 |
| 0124 | [How the discover functions of 0.7.0 are asked and answered](0124-discover-0-7-0.md) | Specification author, 2026-12-22 | DIS-2 to DIS-10, API-7.1 |
| 0125 | [How the cache of 0.8.0 stores, evicts and forgets](0125-cache-0-8-0.md) | Specification author, 2026-12-23 | CCH-1 to CCH-11, REC-9.1a, REC-9.1b, OPS-2.5, OPS-5.4 |
| 0126 | [Which table of Mergus a query reads](0126-mergus-table-names.md) | Specification author, 2026-12-23 | EXD-3.6, EXD-4.1, EXD-4.1a, EXD-4.1b, EXD-4.6, AUD-4.5, RCP-2.3, TST-3.5, TST-3.5a |
| 0127 | [Plain HTTP on one computer](0127-plain-http-on-one-computer.md) | Specification author, 2026-12-23 | API-2.1, API-2.2a, IDN-2.4, IDN-2.4c, IDN-11.2 |
| 0128 | [How the lanes of 0.9.0 are configured, shared and shown](0128-lanes-0-9-0.md) | Specification author, 2026-12-24 | LIM-2 to LIM-11, TST-2.10a |
| 0129 | [0.9.0 reads the manifest contract of Mergus v0.9.1](0129-mergus-0-9-1-manifest.md) | Maintainer, 2026-12-25 | ADM-2.8, TST-3.5, RDM-5 |
| 0130 | [Access by group, a joint change of model and data, and unpublished data](0130-groups-joint-change-and-drafts.md) | Maintainer, 2026-12-25 | RDM-2, RDM-5, RDM-7 |
| 0131 | [The permissions document of Menura 1.9.0](0131-permissions-document.md) | Maintainer, 2026-12-26 | RDM-5, RDM-7 |
| 0132 | [The MCP door of 0.10.0](0132-mcp-door.md) | Specification author (technical decision, FLU-11.1), 2026-12-26 | MCP-2, MCP-3, MCP-4, ENG-1.6, TEC-3.3, TST-3.3, DIS-1.5a, CON-1.6 |
| 0133 | [The summary of an expired day is signed, and its records are verified first](0133-signed-expiry-summaries.md) | Specification author, 2026-12-25 | AUD-9.3a, AUD-9.9a, AUD-9.10 |
| 0134 | [One form before 1.0.0, and the user's data always passes](0134-one-form-before-1-0.md) | Maintainer, 2026-12-27 | RDM-9, PRI-17, RDM-8.7, RDM-8.8, RDM-8.10, CON-1.5, CON-1.6, ADM-8.3, ADM-2.11a, AUD-6.5, OPS-2.14b, TST-2.14 |
| 0135 | [A body that cannot be read closes the connection](0135-body-that-cannot-be-read.md) | Specification author (technical decision, FLU-11.1), 2026-12-28 | API-2.8, API-2.12, TST-2.13 |
| 0136 | [DuckLake catalogs in PostgreSQL and data in object storage, after 1.0.0](0136-postgres-catalog-after-1-0.md) | Maintainer, 2026-12-28 | RDM-6, RDM-7 |
| 0137 | [A fixed message for an element the model marks unusable](0137-fixed-message-for-an-unusable-element.md) | Specification author (technical decision, FLU-11.1), 2026-12-29 | REC-6.4, REC-6.4a, MCP-5.4 |
| 0138 | [The case runner enters in 0.11.0](0138-case-runner.md) | Specification author (technical decision, FLU-11.1), 2026-12-29 | CFS-4.8, RDM-2 |
| 0139 | [What the last reviews of 0.10.0 change](0139-last-reviews-of-0-10-0.md) | Specification author (technical decision, FLU-11.1), 2026-12-30 | ADM-2.12, AUD-8.3, AUD-8.8, OPS-5.4, REC-3.3, TST-3.3, RDM-2 |
| 0140 | [A fingerprint that costs less per row](0140-fingerprint-acc-fp2.md) | Maintainer (the replacement) and specification author (the construction), 2027-01-01 | RCP-3.3, RCP-3.3b, RCP-3.4a, RCP-6.3a, RCP-6.7a, CCH-4.2a, TEC-4.2 |
| 0141 | [How the jobs of 0.11.0 work](0141-jobs-of-0-11-0.md) | Specification author; the dependency and the scope by the maintainer, 2027-01-01 | JOB-1 to JOB-8, API-5, API-6.4, REC-10.3, LIM-2.4b, LIM-2.5a, MCP-4.5, MCP-7.1, ADM-7.2, RCP-7.3, CIN-4.3b |
| 0142 | [What the first issues of 0.11.0 left open, and the permissions document without a date](0142-after-the-fingerprint.md) | Specification author (technical decision, FLU-11.1), 2027-01-02 | DIS-7.1, JOB-5.2b, RDM-5, RDM-7 |
