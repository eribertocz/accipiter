# 0058 — Sources, adoption and upstream pins of 0.3.0

**Decided by:** Specification author (technical decision, FLU-11.1). **Date:** 2026-11-30. **Status:** accepted.

## Context

The review of the 0.3.0 scope found gaps in live sources (EXD-4.9 against EXD-3.6), in the
adoption of a publication at start-up (SES-6.2 without SES-6.1), and in the pins of Mergus and
Menura (ADM-2.8, EXD-2.5, EXD-8.1, TST-3.5, RCP-2.6, RDM-5).

## Decisions

| Gap | Decision | Rules |
|---|---|---|
| Live sources | Only a `live` table of engine `duckdb` (a DuckDB file, attached read-only) is read in 0.3.0. Parquet needs a view, which EXD-3.6 forbids; it waits for `parquet_files`. Other pins and engines: `ACC_EXD_PIN_KIND_UNSUPPORTED` | EXD-4.9 |
| Credential keys | Per data source, as the configuration block already shows (`executors.duckdb.sources.<data_source>`); a local file needs none | EXD-4.11 |
| Adoption without SES-6.1 | The pointer is read once, at start-up. Without an active model the model step is skipped. A failure lets Accipiter start, with an alarm and `ACC_REC_NO_DATA_PUBLICATION` | SES-6.2 |
| Activation without a publication | Refused with `ACC_REC_NO_DATA_PUBLICATION` | ADM-3.4 |
| Supported manifest | `mergus_manifest`, `contract_version` `"1"` (schema v1, `VERSION` 1.0.0), pinned by commit | ADM-2.8, RDM-5.2 |
| Time-zone data | Aligned with Menura EXE-6: the engine's data is the pinned DuckDB build; `producer.tzdata_version` is never compared, so it is not `REXE-03` | EXD-2.5 |
| Menura conformance cases | The `plan` and `runtime_error` cases with `expect.rows`, at the pinned Menura commit | EXD-8.1 |
| Upstream test data | Fetched by git at the pinned commit into `target/upstream/`, verified, never committed; skipped with a line locally, failing in CI | TST-3.5 |
| Unit in the receipt | None in 0.3.0: Menura 1.2.2 has no `business` extension | RCP-2.6 |

## Open dependency

The Mergus examples hold only `ducklake_snapshot` tables. The live-source path of 0.3.0 needs a
Mergus example with a `live` table of engine `duckdb` (RDM-5, "Requested"). Until it is published,
the adoption and validation steps run against the published examples, and the live read is
tested only after it.
