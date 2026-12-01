# 0059 — Administration and API details of 0.3.0

**Decided by:** Specification author (technical decision, FLU-11.1). **Date:** 2026-12-01. **Status:** accepted.

## Context

The review of the 0.3.0 scope (#84) found that the model routes, the `accipiter admin` command,
the start-up and `check --connect` output, request status across replicas, the receipt route and
several API headers were not defined well enough to implement without inventing behavior.

## Decisions

| Gap | Decision | Rules |
|---|---|---|
| Model "location" | The model travels inline in the request body (`{model, label}`, at most 10 MiB); Accipiter never fetches a model from a path or an address, so there is no SSRF surface. The command line reads the local file | ADM-3.1 |
| Model route bodies | One entry shape per version (version, label, registration, proposer, approver, activations); list is newest first; register answers 201, or 200 when already registered | ADM-3.3, `openapi.yaml` |
| Propose and approve | Propose records the proposer; approve needs a proposal (`ACC_ADM_MODEL_NOT_PROPOSED`) and another identity (`ACC_ADM_SECOND_APPROVER_REQUIRED`); both are cleared when another version is activated | ADM-3.4 |
| `accipiter admin` | `--server` (`https`, or `http` to loopback) and `--token-file`; canonical JSON on success (exit 0), `<code>: <message>` on error (exit 1), usage exit 2 | ADM-1.4 |
| HTTP client of the program | A second ENG-1.6 exception: `accipiter-program` may use the outbound HTTPS client libraries of identity, only for `accipiter admin` | ENG-1.6 |
| `check --connect` | One line per target, `ok` or `FAIL <code>`, every target checked, fixed order; exit 0 or 1 | ADM-2.4a |
| Start-up failures | First failure in the order of ADM-2.8, `<code>: <message>`, exit 1 | ADM-2.8 |
| Conditional-write probe | Probe object `_accipiter/probes/<UUIDv7>`, kept; failure `ACC_OPS_CONDITIONAL_WRITE_UNSUPPORTED` | OPS-2.3 |
| Request status across replicas | Kept in the durable store, any replica answers; fixed body; cancel writes a mark read every second, answers 202 (200 if already ended); `ACC_REC_REQUEST_NOT_FOUND` | API-6.1, API-6.2, API-6.4 |
| Receipt route | Stored in the durable store for the audit retention; only the requesting identity reads it; anyone else gets the same 404 `ACC_RCP_NOT_FOUND` | API-4.2 |
| `Idempotency-Key` | `ACC_NOT_YET_AVAILABLE` (0.11.0), as the field (decision 0055) | API-3.2 |
| 406 | Only when `Accept` admits no media range of the requested format; errors are always problem documents | API-3.3 |
| Compression | Identity encoding in 0.3.0: no compression crate is approved | API-3.4 |
| Served description | Bundled to one JSON document at build time, embedded, so relative `$ref`s never reach a client | API-8.1 |

New codes, with ERR-1.10 messages: `ACC_ADM_MODEL_REQUEST_INVALID`, `ACC_ADM_MODEL_NOT_PROPOSED`,
`ACC_REC_REQUEST_NOT_FOUND`, `ACC_OPS_CONDITIONAL_WRITE_UNSUPPORTED`. Messages were also added for
the existing `ACC_ADM_MODEL_NOT_FOUND` and `ACC_RCP_NOT_FOUND`, which 0.3.0 routes return.

## Consequences

No new rule identifiers: every decision is a sentence in an existing rule, so coverage totals do
not change.
