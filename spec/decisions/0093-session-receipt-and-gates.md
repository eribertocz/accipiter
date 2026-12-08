# 0093 — Live tables in the session and the receipt, versioned data in the receipt, and the gates of 0.4.0

**Decided by:** Specification author (technical decision, FLU-11.1). **Date:** 2026-12-08. **Status:** accepted.

## Context

Issue #191 lists gaps that block 0.4.0. Gaps 16 to 19 concern the receipt of versioned data and
of sessions; gaps 24 and 25, the Consistency and Compatibility gates; a recommended item, the
Mergus test data. SES-8.1 asked every receipt of a session with live tables to state it, while
RCP-2.5 adds `live_tables` only when a table read has no version. `has_live_tables` (SES-5.1) and
the exact form of `data_versions_hash` for versioned data were undefined, as were the end of the
audit retention used by RCP-2.8 and the grammar of `fresh`. The Consistency gate of 0.4.0 required
a withdrawn publication, which enters in 0.7.0 (SES-6.8, RDM-5), and nothing said how the
Compatibility gate obtains data written by the earlier version.

## Decision

- **Live table (RCP-2.3).** A table read has a version when its manifest entry has `live = false`
  and a `data_token`; any other table is live (`live = true`, level F, which Mergus gives no
  `data_token`, MG-REQ-0251.3). An entry that breaks MG-REQ-0251 is treated as live, which only
  lowers the trust status. `has_live_tables` (SES-5.1) is true when some table of the session's
  manifest is live.
- **SES-8.1 against RCP-2.5.** RCP-2.5 wins: the description states live tables for the whole
  session, and only the receipt of a request that reads a live table carries `live_tables`. A
  receipt that warns about a table the request did not read would be false.
- **`data_versions_hash` (RCP-2.3).** `sha256:` and the hexadecimal SHA-256 of the RFC 8785 form
  of the sorted list of `{"table": <name>, "version": <data_token or null>}`. The version is
  `data_token`, not `data_version` or `pin`, because equal tokens always mean equal data
  (MG-REQ-0251): a publication that did not change a table keeps its hash. The name is the
  manifest's logical `name` (MG-REQ-0253.1), not `physical` or the plan's `source`, because the
  user level must not depend on physical names (RCP-1.4). 0.3.0 hashed the `source`; its signed
  receipts are not changed, since verification checks the signature, not this hash.
- **RCP-2.8 before AUD-9.1.** `audit.retention_days` is already required since 0.3.0 (ADM-2.9),
  so 0.4.0 uses both terms at once and nothing needs to wait for 0.5.0. The end of the retention is
  the start of the period of the start record (AUD-5.1) plus `retention_days` days: deletion is by
  whole periods (AUD-9.2), so no record is deleted before that instant, and the date never promises
  more than the audit log keeps.
- **`fresh` (RCP-2.5).** Mergus's grammar (MG-REQ-0366.5): a positive integer and one unit of `m`,
  `h` or `d`. An unparsable value counts as `data_stale`: a receipt must not say up to date when it
  could not check, and the request is still answered, since staleness is a warning. Rejecting the
  publication instead would stop a whole environment for one target.
- **Consistency gate (RDM-3, TST-2.8).** 0.4.0 covers publications during sessions and a
  defective publication; the withdrawn publication joins in 0.7.0 with SES-6.8 and the Mergus
  marker.
- **Compatibility gate (ADM-8.3, TST-2.14).** The test downloads the release binary of N for its
  platform and checks it against the release's `SHA256SUMS`: building an old tag needs its whole
  toolchain, and generated artifacts may not be committed. From 0.3.0 to 0.4.0 it reads the audit
  log, kept receipts, `receipt-keys/` and the model registry; 0.3.0 has no adoption list, tickets,
  cache or jobs. A 0.3.0 replica answers `ACC_NOT_YET_AVAILABLE` to the session routes and to a
  ticket in `session`, which is accepted for the first version of a function.
- **Mergus test data (TST-3.5).** The Mergus examples point to stores no test can serve, so only
  adoption tests use them; end-to-end reads build their publication by hand.

## Consequences

Rules RCP-2.3, RCP-2.5, RCP-2.8, SES-5.1, SES-8.1, ADM-8.3, TST-2.8, TST-2.14 and TST-3.5 and the
RDM-3 gate rows change. All of them belong to 0.4.0 or are test rules; no released contract
changes. The receipt of 0.4.0 puts a different `table` name in the hash than 0.3.0 did for the
same live-only request.
